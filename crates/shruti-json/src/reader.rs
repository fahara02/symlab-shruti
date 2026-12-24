//! Reading JSON from the host. Every value is checked where it is read, and a wrong one becomes a
//! `JsonProblem` that names its path (`command.answer.items[0].spans`) and what was expected.
//! Objects refuse keys they do not know, so a misspelt key is reported instead of ignored.

use std::fmt;

use serde_json::{Map, Value};

/// JSON from the host that does not fit: where it is and what was wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonProblem {
    /// The path of the value, such as `command.wish.number`.
    pub path: String,
    /// What was wrong with it.
    pub problem: String,
}

impl JsonProblem {
    /// A problem at `path`.
    #[must_use]
    pub fn new(path: &str, problem: &str) -> JsonProblem {
        JsonProblem {
            path: path.to_owned(),
            problem: problem.to_owned(),
        }
    }
}

impl fmt::Display for JsonProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.path, self.problem)
    }
}

impl std::error::Error for JsonProblem {}

/// Parses JSON text; `what` names the whole value in a problem.
pub fn parse(text: &str, what: &str) -> Result<Value, JsonProblem> {
    serde_json::from_str(text).map_err(|error| {
        let problem = format!("not valid JSON ({error})");
        JsonProblem::new(what, &problem)
    })
}

/// A JSON object being read, with the path that leads to it.
pub struct Object<'json> {
    map: &'json Map<String, Value>,
    path: String,
}

impl<'json> Object<'json> {
    /// Opens `value` as an object, refusing every key not in `known`.
    pub fn open(
        value: &'json Value,
        path: &str,
        known: &[&str],
    ) -> Result<Object<'json>, JsonProblem> {
        let Value::Object(map) = value else {
            return Err(JsonProblem::new(path, "expected an object"));
        };
        if let Some(key) = map.keys().find(|key| !known.contains(&key.as_str())) {
            let problem = format!("unknown key \"{key}\"; known keys: {}", known.join(", "));
            return Err(JsonProblem::new(path, &problem));
        }
        Ok(Object {
            map,
            path: path.to_owned(),
        })
    }

    /// The `kind` tag of an object that stands for one variant of an enum.
    pub fn kind_of(value: &'json Value, path: &str) -> Result<&'json str, JsonProblem> {
        let Some(map) = value.as_object() else {
            return Err(JsonProblem::new(path, "expected an object with a \"kind\""));
        };
        let kind = map.get("kind");
        match kind {
            Some(Value::String(kind)) => Ok(kind),
            _ => Err(JsonProblem::new(&join(path, "kind"), "expected a string")),
        }
    }

    /// The path of one of this object's keys.
    #[must_use]
    pub fn path_of(&self, key: &str) -> String {
        join(&self.path, key)
    }

    /// The value of `key`; `None` when it is missing or `null`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&'json Value> {
        self.map.get(key).filter(|value| !value.is_null())
    }

    /// The value of `key`, which must be there.
    pub fn required(&self, key: &str) -> Result<&'json Value, JsonProblem> {
        self.get(key)
            .ok_or_else(|| JsonProblem::new(&self.path_of(key), "missing"))
    }

    /// A whole number that fits `Whole`.
    pub fn whole<Whole: TryFrom<u64>>(&self, key: &str) -> Result<Whole, JsonProblem> {
        whole_value(self.required(key)?, &self.path_of(key))
    }

    /// A whole number, or `default` when the key is missing.
    pub fn whole_or<Whole: TryFrom<u64>>(
        &self,
        key: &str,
        default: Whole,
    ) -> Result<Whole, JsonProblem> {
        self.optional_whole(key)
            .map(|value| value.unwrap_or(default))
    }

    /// A whole number, or `None` when the key is missing or `null`.
    pub fn optional_whole<Whole: TryFrom<u64>>(
        &self,
        key: &str,
    ) -> Result<Option<Whole>, JsonProblem> {
        self.get(key)
            .map(|value| whole_value(value, &self.path_of(key)))
            .transpose()
    }

    /// A true or false, or `default` when the key is missing.
    pub fn bool_or(&self, key: &str, default: bool) -> Result<bool, JsonProblem> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::Bool(value)) => Ok(*value),
            Some(_) => Err(JsonProblem::new(
                &self.path_of(key),
                "expected true or false",
            )),
        }
    }

    /// A string, which must be there.
    pub fn string(&self, key: &str) -> Result<String, JsonProblem> {
        text(self.required(key)?, &self.path_of(key))
    }

    /// A string, or an empty one when the key is missing.
    pub fn string_or_empty(&self, key: &str) -> Result<String, JsonProblem> {
        self.get(key)
            .map_or(Ok(String::new()), |value| text(value, &self.path_of(key)))
    }

    /// A string, or `None` when the key is missing or `null`.
    pub fn optional_string(&self, key: &str) -> Result<Option<String>, JsonProblem> {
        self.get(key)
            .map(|value| text(value, &self.path_of(key)))
            .transpose()
    }

    /// The elements of an array, each with its path; empty when the key is missing.
    pub fn array(&self, key: &str) -> Result<Vec<(&'json Value, String)>, JsonProblem> {
        let Some(value) = self.get(key) else {
            return Ok(Vec::new());
        };
        elements(value, &self.path_of(key))
    }

    /// An array of strings; empty when the key is missing.
    pub fn strings(&self, key: &str) -> Result<Vec<String>, JsonProblem> {
        self.array(key)?
            .into_iter()
            .map(|(value, path)| text(value, &path))
            .collect()
    }

    /// An array of whole numbers; empty when the key is missing.
    pub fn wholes<Whole: TryFrom<u64>>(&self, key: &str) -> Result<Vec<Whole>, JsonProblem> {
        self.array(key)?
            .into_iter()
            .map(|(value, path)| whole_value(value, &path))
            .collect()
    }
}

/// The elements of an array value, each with its path.
pub fn elements<'json>(
    value: &'json Value,
    path: &str,
) -> Result<Vec<(&'json Value, String)>, JsonProblem> {
    let Value::Array(items) = value else {
        return Err(JsonProblem::new(path, "expected an array"));
    };
    let paths = (0_u64..).map(|index| format!("{path}[{index}]"));
    Ok(items.iter().zip(paths).collect())
}

/// A whole number that fits `Whole` and that JavaScript holds exactly.
pub fn whole_value<Whole: TryFrom<u64>>(value: &Value, path: &str) -> Result<Whole, JsonProblem> {
    value
        .as_u64()
        .filter(|number| *number <= JS_INTEGER_MAX)
        .and_then(|number| Whole::try_from(number).ok())
        .ok_or_else(|| {
            let problem = format!("expected a whole number {}", range::<Whole>());
            JsonProblem::new(path, &problem)
        })
}

/// The largest whole number a JavaScript number holds exactly (`Number.MAX_SAFE_INTEGER`).
/// A larger one would arrive changed, so it is refused rather than taken.
pub const JS_INTEGER_MAX: u64 = 9_007_199_254_740_991;

/// A string.
pub fn text(value: &Value, path: &str) -> Result<String, JsonProblem> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| JsonProblem::new(path, "expected a string"))
}

/// The range of whole numbers `Whole` holds, for a problem's text.
fn range<Whole: TryFrom<u64>>() -> String {
    let limits = [u64::from(u16::MAX), u64::from(u32::MAX)];
    let largest = limits
        .into_iter()
        .find(|limit| Whole::try_from(limit.saturating_add(1)).is_err())
        .unwrap_or(JS_INTEGER_MAX);
    format!("from 0 to {largest}")
}

/// A key's path below `path`.
fn join(path: &str, key: &str) -> String {
    format!("{path}.{key}")
}
