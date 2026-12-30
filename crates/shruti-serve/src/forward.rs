//! Sound to the host (`forward_sound` on a profile; `docs/host-api.md`). The hub keeps no
//! recording; a host that keeps each part's sound, with consent, asks for it here. When a part is
//! heard, its sound goes to a spool on disk (a WAV file and a small JSON beside it, written then
//! renamed, so a crash leaves no half file); a task posts each one to the host's sink, again with a
//! growing, jittered pause, until the host answers 2xx or `410 Gone`, or the hold is over. The
//! spool is bounded in bytes: a part that does not fit is reported, never dropped silently.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use shruti_server::{DictationId, Hub};

/// Where a profile's sound goes.
#[derive(Clone)]
pub struct ForwardPlan {
    /// The sink.
    pub url: String,
    /// How long one post may take.
    pub timeout: Duration,
    /// The token sent to it, if any.
    pub token: Option<String>,
}

impl std::fmt::Debug for ForwardPlan {
    /// No address and no token.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ForwardPlan")
            .field("timeout_ms", &self.timeout.as_millis())
            .finish_non_exhaustive()
    }
}

/// The spool of parts waiting to go to their host.
pub struct Spool {
    folder: PathBuf,
    bytes_max: u64,
    hold: Duration,
    /// Parts that could not be forwarded, for the committer: (dictation, part, why).
    failed: Mutex<Vec<(String, u32, &'static str)>>,
    /// When each spooled file may be tried again, and how many tries it had.
    retry: Mutex<BTreeMap<String, (u64, u32)>>,
}

/// The milliseconds since the epoch now.
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// A mono PCM16 WAV of these samples.
fn wav(samples: &[i16], rate: u32) -> Vec<u8> {
    let data = u32::try_from(samples.len().saturating_mul(2)).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(44_usize.saturating_add(samples.len().saturating_mul(2)));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&data.saturating_add(36).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&rate.saturating_mul(2).to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// The SHA-256 of bytes, in hex: `Shruti-Sha256`, of the whole WAV body, header included.
fn sha256_hex(bytes: &[u8]) -> String {
    crate::marks::hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

impl Spool {
    /// A spool in this folder (made if needed), bounded in bytes; parts older than `hold` go.
    ///
    /// # Errors
    ///
    /// The folder could not be made.
    pub fn new(folder: PathBuf, bytes_max: u64, hold: Duration) -> std::io::Result<Spool> {
        fs::create_dir_all(&folder)?;
        Ok(Spool {
            folder,
            bytes_max,
            hold,
            failed: Mutex::new(Vec::new()),
            retry: Mutex::new(BTreeMap::new()),
        })
    }

    /// The bytes waiting in the spool.
    fn bytes(&self) -> u64 {
        fs::read_dir(&self.folder).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.metadata().ok())
                .map(|meta| meta.len())
                .fold(0_u64, u64::saturating_add)
        })
    }

    /// Keeps a heard part's sound for its host, once per part. A part that does not fit is
    /// reported as `spoolFull`.
    pub fn keep(
        &self,
        (dictation, part): (&DictationId, u32),
        (samples, rate): (&[i16], u32),
        plan: &ForwardPlan,
    ) {
        self.keep_traced((dictation, part), (samples, rate), (plan, None));
    }

    /// As [`Spool::keep`], with the dictation's `traceparent` sent with the part when known.
    pub fn keep_traced(
        &self,
        (dictation, part): (&DictationId, u32),
        (samples, rate): (&[i16], u32),
        (plan, trace): (&ForwardPlan, Option<String>),
    ) {
        let name = format!("{}.{part}", dictation.as_str());
        let wav_path = self.folder.join(format!("{name}.wav"));
        if wav_path.exists() || self.folder.join(format!("{name}.ogg")).exists() {
            return;
        }
        let body = wav(samples, rate);
        let size = u64::try_from(body.len()).unwrap_or(u64::MAX);
        if self.bytes().saturating_add(size) > self.bytes_max {
            self.fail(dictation.as_str(), part, "spoolFull");
            return;
        }
        let meta = json!({
            "dictationId": dictation.as_str(), "part": part, "sha256": sha256_hex(&body),
            "soundSha256": crate::marks::sound_sha256(samples),
            "url": plan.url,
            "timeoutMs": u64::try_from(plan.timeout.as_millis()).unwrap_or(u64::MAX),
            "token": plan.token, "keptAtMs": now_ms(), "traceparent": trace,
        });
        let written = write_then_rename(
            &self.folder.join(format!("{name}.json")),
            meta.to_string().as_bytes(),
        )
        .and_then(|()| write_then_rename(&wav_path, &body));
        if written.is_err() {
            self.fail(dictation.as_str(), part, "spoolFailed");
        }
    }

    /// Keeps a heard Sankshep part for its host as its Ogg file, made from the packets the
    /// client sent (never encoded again), with `compressedSha256` and the decoded samples'
    /// `soundSha256`; once per part.
    pub fn keep_compressed(
        &self,
        (dictation, part): (&DictationId, u32),
        (kept, ogg): (&crate::sankshep::Kept, &[u8]),
        (plan, trace): (&ForwardPlan, Option<String>),
    ) {
        let name = format!("{}.{part}", dictation.as_str());
        let ogg_path = self.folder.join(format!("{name}.ogg"));
        if ogg_path.exists() || self.folder.join(format!("{name}.wav")).exists() {
            return;
        }
        let size = u64::try_from(ogg.len()).unwrap_or(u64::MAX);
        if self.bytes().saturating_add(size) > self.bytes_max {
            self.fail(dictation.as_str(), part, "spoolFull");
            return;
        }
        let meta = json!({
            "dictationId": dictation.as_str(), "part": part, "sha256": sha256_hex(ogg),
            "soundSha256": kept.sound_sha256, "compressedSha256": kept.compressed_sha256,
            "file": "ogg", "contentType": shruti_sankshep_sidecar::ogg::MIME,
            "url": plan.url,
            "timeoutMs": u64::try_from(plan.timeout.as_millis()).unwrap_or(u64::MAX),
            "token": plan.token, "keptAtMs": now_ms(), "traceparent": trace,
        });
        let written = write_then_rename(
            &self.folder.join(format!("{name}.json")),
            meta.to_string().as_bytes(),
        )
        .and_then(|()| write_then_rename(&ogg_path, ogg));
        if written.is_err() {
            self.fail(dictation.as_str(), part, "spoolFailed");
        }
    }

    fn fail(&self, dictation: &str, part: u32, why: &'static str) {
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        if failed.len() < 10_000 {
            failed.push((dictation.to_owned(), part, why));
        }
    }

    /// The parts that could not be forwarded since the last call, for the committer.
    pub fn take_failed(&self) -> Vec<(String, u32, &'static str)> {
        std::mem::take(&mut *self.failed.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// One pass: tries each spooled part that is due; posts happen on this thread.
    pub fn pass(&self, hub: &Hub, marks: &crate::marks::Marks) {
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return;
        };
        let metas: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .take(1_000)
            .collect();
        for meta_path in metas {
            self.try_one(&meta_path, hub, marks);
        }
    }

    fn try_one(&self, meta_path: &Path, hub: &Hub, marks: &crate::marks::Marks) {
        let key = meta_path.to_string_lossy().into_owned();
        let now = now_ms();
        if !self.due(&key, now) {
            return;
        }
        let Some((meta, dictation, part, kept_at)) = read_meta(meta_path) else {
            let _gone = fs::remove_file(meta_path);
            return;
        };
        let file = meta.get("file").and_then(Value::as_str) == Some("ogg");
        let wav_path = meta_path.with_extension(if file { "ogg" } else { "wav" });
        let hold_ms = u64::try_from(self.hold.as_millis()).unwrap_or(u64::MAX);
        if now.saturating_sub(kept_at) > hold_ms {
            self.release(meta_path, &wav_path, &key);
            self.fail(&dictation, part, "holdExpired");
            return;
        }
        let Ok(body) = fs::read(&wav_path) else {
            return;
        };
        let owner = DictationId::parse(&dictation)
            .and_then(|id| hub.status(&id))
            .and_then(|status| status.owner);
        let names = owner_tenant_person(owner.as_deref());
        let start = marks.of(&dictation, part).and_then(|mark| mark.part_start);
        let names = (names.0.as_deref(), names.1.as_deref());
        match post(&meta, &body, (&dictation, part, start), names) {
            Some(status) if (200..300).contains(&status) || status == 410 => {
                self.release(meta_path, &wav_path, &key);
            }
            _ => self.later(&key, now),
        }
    }

    /// Whether a spooled part may be tried now.
    fn due(&self, key: &str, now: u64) -> bool {
        let retry = self.retry.lock().unwrap_or_else(PoisonError::into_inner);
        retry.get(key).is_none_or(|(at, _tries)| *at <= now)
    }

    fn release(&self, meta_path: &Path, wav_path: &Path, key: &str) {
        let _wav = fs::remove_file(wav_path);
        let _meta = fs::remove_file(meta_path);
        let _old = self
            .retry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }

    /// The next try: from 1 s, doubling, at most 60 s, with jitter.
    fn later(&self, key: &str, now: u64) {
        let mut retry = self.retry.lock().unwrap_or_else(PoisonError::into_inner);
        let tries = retry.get(key).map_or(0, |(_at, tries)| *tries);
        let pause = 1_000_u64
            .saturating_mul(2_u64.saturating_pow(tries.min(6)))
            .min(60_000);
        let half = pause.checked_div(2).unwrap_or(0);
        let jitter = now.checked_rem(half.max(1)).unwrap_or(0);
        let at = now.saturating_add(half).saturating_add(jitter);
        let _old = retry.insert(key.to_owned(), (at, tries.saturating_add(1)));
    }
}

/// A spooled part's record: itself, its dictation, its part and when it was kept.
fn read_meta(path: &Path) -> Option<(Value, String, u32, u64)> {
    let meta: Value = serde_json::from_str(&fs::read_to_string(path).ok()?).ok()?;
    let dictation = meta.get("dictationId")?.as_str()?.to_owned();
    let part = u32::try_from(meta.get("part")?.as_u64()?).ok()?;
    let kept_at = meta.get("keptAtMs")?.as_u64()?;
    Some((meta, dictation, part, kept_at))
}

/// The tenant and person of a dictation's owner.
fn owner_tenant_person(owner: Option<&str>) -> (Option<String>, Option<String>) {
    let Some(owner) = owner else {
        return (None, None);
    };
    let (principal, person) = match owner.split_once('\u{0}') {
        Some((principal, person)) => (principal, Some(person.to_owned())),
        None => (owner, None),
    };
    (crate::hooks::split(principal).1.map(str::to_owned), person)
}

/// Writes a file under a temporary name, then renames it into place.
fn write_then_rename(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension("part");
    fs::write(&temporary, bytes)?;
    fs::rename(&temporary, path)
}

/// The headers of a post that are there only when known: the samples' digest, the part's start,
/// the tenant, the person, the dictation's trace and the sink's token.
fn optional_headers(
    meta: &Value,
    start: Option<u64>,
    (tenant, person): (Option<&str>, Option<&str>),
) -> Vec<(&'static str, String)> {
    let text = |key: &str| meta.get(key).and_then(Value::as_str).map(str::to_owned);
    [
        ("Shruti-Sound-Sha256", text("soundSha256")),
        ("Shruti-Compressed-Sha256", text("compressedSha256")),
        ("Shruti-Part-Start", start.map(|start| start.to_string())),
        ("Shruti-Tenant", tenant.map(str::to_owned)),
        ("Shruti-OnBehalfOf", person.map(str::to_owned)),
        ("traceparent", text("traceparent")),
        (
            "Authorization",
            text("token").map(|token| format!("Bearer {token}")),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| (name, value)))
    .collect()
}

/// Posts one part; the status, or `None` when it did not reach the host.
fn post(
    meta: &Value,
    body: &[u8],
    (dictation, part, start): (&str, u32, Option<u64>),
    (tenant, person): (Option<&str>, Option<&str>),
) -> Option<u16> {
    let url = meta.get("url").and_then(Value::as_str)?;
    let timeout = Duration::from_millis(
        meta.get("timeoutMs")
            .and_then(Value::as_u64)
            .unwrap_or(5_000),
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let content_type = meta.get("contentType").and_then(Value::as_str);
    let mut request = agent
        .post(url)
        .header("Content-Type", content_type.unwrap_or("audio/wav"))
        .header("Shruti-Dictation", dictation)
        .header("Shruti-Part", part.to_string())
        .header(
            "Shruti-Sha256",
            meta.get("sha256")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
    for (name, value) in optional_headers(meta, start, (tenant, person)) {
        request = request.header(name, value);
    }
    request
        .send(body)
        .ok()
        .map(|response| response.status().as_u16())
}

/// Runs the spool's passes every second until the server stops.
pub async fn run(spool: Arc<Spool>, served: Arc<crate::served::Served>) {
    let mut shutdown = served.shutdown.clone();
    loop {
        let spool = Arc::clone(&spool);
        let served_now = Arc::clone(&served);
        let _done =
            tokio::task::spawn_blocking(move || spool.pass(&served_now.hub, &served_now.marks))
                .await;
        tokio::select! {
            () = crate::pump::stopping(&mut shutdown) => return,
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wav_has_its_header_and_samples() {
        let bytes = wav(&[1, -1], 16_000);
        assert_eq!(bytes.len(), 48);
        assert_eq!(bytes.get(..4), Some(&b"RIFF"[..]));
        assert_eq!(bytes.get(44..48), Some(&[1, 0, 255, 255][..]));
        assert_eq!(sha256_hex(b"").len(), 64);
    }

    // covers: REQ-SERVE-050
    #[test]
    fn forwarded_sound_says_the_digest_of_its_samples_as_the_phrase_does() {
        let folder = std::env::temp_dir().join(format!("shruti-forward-{}", std::process::id()));
        let spool = Spool::new(folder.clone(), 1_000_000, Duration::from_secs(60)).unwrap();
        let plan = ForwardPlan {
            url: "http://127.0.0.1:9/".to_owned(),
            timeout: Duration::from_millis(10),
            token: None,
        };
        let dictation = DictationId::parse("d-1").unwrap();
        spool.keep((&dictation, 3), (&[1, -1], 16_000), &plan);
        let (meta, _dictation, part, _kept) = read_meta(&folder.join("d-1.3.json")).unwrap();
        let body = fs::read(folder.join("d-1.3.wav")).unwrap();
        assert_eq!(part, 3);
        let pcm = crate::marks::sound_sha256(&[1, -1]);
        assert_eq!(
            meta.get("soundSha256").and_then(Value::as_str),
            Some(pcm.as_str())
        );
        assert_eq!(
            meta.get("sha256").and_then(Value::as_str),
            Some(sha256_hex(&body).as_str()),
            "the old header stays the WAV's"
        );
        let samples = body.get(44..).unwrap();
        let again =
            crate::marks::hex(ring::digest::digest(&ring::digest::SHA256, samples).as_ref());
        assert_eq!(again, pcm, "the samples after the 44-byte header");
        let _gone = fs::remove_dir_all(folder);
    }

    // covers: REQ-SANKSHEP-006
    #[test]
    fn a_sankshep_part_is_forwarded_as_its_ogg_file_with_both_digests() {
        let folder =
            std::env::temp_dir().join(format!("shruti-forward-ogg-{}", std::process::id()));
        let spool = Spool::new(folder.clone(), 1_000_000, Duration::from_secs(60)).unwrap();
        let plan = ForwardPlan {
            url: "http://127.0.0.1:9/".to_owned(),
            timeout: Duration::from_millis(10),
            token: None,
        };
        let packets = shruti_sankshep_sidecar::fake::encode(&[5; 640]);
        let kept = crate::sankshep::Kept {
            compressed_sha256: shruti_sankshep_sidecar::ogg::compressed_sha256(&packets),
            sound_sha256: crate::marks::sound_sha256(&[5; 640]),
            packets: packets.into(),
            pre_skip: 0,
            samples: 640,
        };
        let ogg = kept.ogg();
        let dictation = DictationId::parse("d-2").unwrap();
        spool.keep_compressed((&dictation, 1), (&kept, &ogg), (&plan, None));
        spool.keep((&dictation, 1), (&[1, -1], 16_000), &plan);
        let (meta, _dictation, _part, _kept) = read_meta(&folder.join("d-2.1.json")).unwrap();
        let text = |key: &str| meta.get(key).and_then(Value::as_str).unwrap().to_owned();
        assert_eq!(fs::read(folder.join("d-2.1.ogg")).unwrap(), ogg);
        assert!(!folder.join("d-2.1.wav").exists(), "once per part");
        assert_eq!(text("contentType"), "audio/ogg; codecs=opus");
        assert_eq!(text("compressedSha256"), kept.compressed_sha256);
        assert_eq!(text("soundSha256"), kept.sound_sha256);
        assert_eq!(text("sha256"), sha256_hex(&ogg));
        let headers = optional_headers(&meta, Some(0), (None, None));
        assert!(
            headers
                .iter()
                .any(|(name, _)| *name == "Shruti-Compressed-Sha256")
        );
        let _gone = fs::remove_dir_all(folder);
    }

    #[test]
    fn owners_give_their_tenant_and_person() {
        assert_eq!(
            owner_tenant_person(Some("t-3\u{1f}host\u{0}p-1")),
            (Some("t-3".to_owned()), Some("p-1".to_owned()))
        );
        assert_eq!(owner_tenant_person(None), (None, None));
    }
}
