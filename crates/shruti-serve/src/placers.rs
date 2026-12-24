//! The placers of the binary's dictations, from their profiles: the rule placer from
//! `shruti-place`, which works on this computer, or an AI placer from `shruti-place-ai` (cargo
//! feature `ai-placers`), which sends the heard words to its model's provider, with the rule
//! placer behind it when the config says so.

use shruti_hear::{Place, RulePlace};
use shruti_place::{Description, RulePlacer};

use crate::profiles::{PlacerPlan, ProfilePlan};

/// The placer of one dictation of the profile; `None` when the profile places nothing.
pub fn place(profile: &ProfilePlan) -> Option<Box<dyn Place + Send>> {
    match profile.placer.as_ref()? {
        PlacerPlan::Rules => Some(rules(profile.description.clone())),
        #[cfg(feature = "ai-placers")]
        PlacerPlan::Ai(plan) => ai_place(plan, profile.description.clone()),
    }
}

/// The rule placer of the described fields.
fn rules(description: Description) -> Box<dyn Place + Send> {
    Box::new(RulePlace::new(RulePlacer::new(description)))
}

/// An AI placer of the described fields, with the rule placer behind it when asked; `None`
/// when its model cannot be made.
#[cfg(feature = "ai-placers")]
pub fn ai_place(
    plan: &crate::profiles::AiPlan,
    description: Description,
) -> Option<Box<dyn Place + Send>> {
    use shruti_place_ai::{AnthropicModel, OpenAiModel};
    let settings = plan.settings.clone();
    match plan.provider {
        crate::profiles::Provider::Anthropic => {
            let model = AnthropicModel::new(settings).ok()?;
            Some(boxed(model, description, plan.fallback_rules))
        }
        crate::profiles::Provider::OpenAi => {
            let model = OpenAiModel::new(settings).ok()?;
            Some(boxed(model, description, plan.fallback_rules))
        }
    }
}

/// An AI placer on a model, alone or before the rule placer.
#[cfg(feature = "ai-placers")]
fn boxed<M>(model: M, description: Description, fallback: bool) -> Box<dyn Place + Send>
where
    M: shruti_place_ai::Model + Send + 'static,
{
    let ai = shruti_place_ai::AiPlacer::new(description.clone(), model);
    if fallback {
        let rule = RulePlace::new(RulePlacer::new(description));
        Box::new(shruti_place_ai::Fallback::new(ai, rule))
    } else {
        Box::new(ai)
    }
}
