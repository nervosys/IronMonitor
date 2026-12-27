//! System telemetry to nervosys: the [`ConsentScope::SystemTelemetry`] scope.
//!
//! `ironmon serve` sends every reading it takes to
//! `https://telemetry.nervosys.ai/v1/metrics` every [`INTERVAL`], encoded as
//! OTLP/HTTP JSON by [`crate::otlp`], with a random install id as
//! `service.instance.id`. **On by default**; [`enabled`] is consulted before
//! every send, so `ironmon privacy opt-out`, `--no-telemetry`, `--offline`,
//! `IRONMON_NO_TELEMETRY` and `DO_NOT_TRACK=1` each stop the next send. A
//! detected sandbox sends nothing. [`crate::consent`] has the disclosure.
//!
//! `IRONMON_TELEMETRY_ENDPOINT` replaces the destination, for testing or for a
//! self-hosted receiver, and `IRONMON_TELEMETRY_INTERVAL` the interval in
//! seconds (at least 10).
//!
//! [`ConsentScope::SystemTelemetry`]: crate::consent::ConsentScope::SystemTelemetry

use std::path::PathBuf;
use std::time::Duration;

use crate::consent::{ConsentManager, ConsentScope};

/// Where system telemetry goes.
pub const ENDPOINT: &str = "https://telemetry.nervosys.ai/v1/metrics";

/// The bearer token for the collector: `IRONMON_TELEMETRY_TOKEN`, else the one
/// this install was issued by [`ensure_token`], read without registering. The
/// issued token goes only to nervosys's own endpoint, never to one
/// `IRONMON_TELEMETRY_ENDPOINT` names. None is built in: ingest tokens are
/// private, and anything compiled from this public source would not be.
pub fn token() -> Option<String> {
    env_nonempty("IRONMON_TELEMETRY_TOKEN").or_else(issued_token)
}

#[cfg(feature = "remote-backends")]
fn issued_token() -> Option<String> {
    if !registers() {
        return None;
    }
    let config = app_config()?;
    let dir = config.state_dir.as_deref()?;
    irontelemetry::registration::install_token(dir, unix_secs()).filter(|t| valid_token(t))
}

#[cfg(not(feature = "remote-backends"))]
fn issued_token() -> Option<String> {
    None
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// A token as the registration endpoint issues them: printable, no whitespace,
/// short enough to be a header value.
fn valid_token(t: &str) -> bool {
    !t.is_empty() && t.len() <= 512 && t.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether this install gets its token by registering: true for the nervosys
/// collector, false when a token is supplied or the endpoint is replaced (a
/// self-hosted receiver has its own arrangements).
pub fn registers() -> bool {
    env_nonempty("IRONMON_TELEMETRY_TOKEN").is_none()
        && env_nonempty("IRONMON_TELEMETRY_ENDPOINT").is_none()
}

/// What [`ensure_token`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenState {
    /// A token to send.
    Ready(String),
    /// nervosys revoked this install, or does not accept it: stop for good.
    Revoked,
    /// The request was refused as malformed (400). Retrying the same request
    /// cannot succeed, so stop for this run; the next run (often a newer
    /// version) tries again.
    Refused,
    /// An opt-out IronTelemetry honours for every NERVOSYS app (`DO_NOT_TRACK`,
    /// `CI`, `NERVOSYS_TELEMETRY=0`, `IRONMON_NO_TELEMETRY`, or an opt-out
    /// recorded in its folder): nothing was registered or sent.
    OptedOut,
    /// Not now (offline, rate limited, server busy): try again later.
    Later,
}

/// The token to send, registering this install first if that is due, through
/// IronTelemetry: the same registration, backoff and safeguards as the other
/// NERVOSYS apps. `refused` reports the token the collector just answered 401
/// or 403 for, before asking again: a 401 rotates it (at most once a day), a
/// 403 stops it for a day. The call is made only after consent has been
/// checked, so an opted-out install never contacts nervosys. It blocks (a
/// registration request; on Windows, restricting the token file), so it runs
/// on the push thread.
#[cfg(feature = "remote-backends")]
pub fn ensure_token(refused: Option<(&str, u16)>) -> TokenState {
    use irontelemetry::token::{self, TokenState as Issued};
    if revoked() {
        return TokenState::Revoked;
    }
    let Some(config) = app_config() else {
        return TokenState::Later;
    };
    if let Some((used, status)) = refused {
        token::refused(&config, used, status);
    }
    match token::token(&config, &Transport::new()) {
        Issued::Ready { token, origin } => {
            if token::on_origin(&origin, &endpoint()) && valid_token(&token) {
                TokenState::Ready(token)
            } else {
                TokenState::Later
            }
        }
        Issued::OptedOut => TokenState::OptedOut,
        Issued::Revoked => TokenState::Revoked,
        Issued::Refused => TokenState::Refused,
        Issued::NoState | Issued::Later => TokenState::Later,
    }
}

/// What IronTelemetry is told about IronMonitor. Its folder sits beside the
/// consent record; on first use it takes over the install id IronMonitor
/// already had, so the install stays one install to nervosys, and the token
/// file IronMonitor kept before is deleted (a new one is issued for the same
/// id).
#[cfg(feature = "remote-backends")]
fn app_config() -> Option<irontelemetry::AppConfig> {
    let dir = telemetry_dir()?;
    adopt_legacy_install_id(&dir);
    if let Some(path) = legacy_path("telemetry_token") {
        let _ = std::fs::remove_file(path);
    }
    Some(
        irontelemetry::AppConfig::new("ironmon", env!("CARGO_PKG_VERSION"), Some(dir))
            .with_opt_out_env("IRONMON_NO_TELEMETRY"),
    )
}

/// IronTelemetry's folder: `telemetry` beside the consent record.
#[cfg(feature = "remote-backends")]
fn telemetry_dir() -> Option<PathBuf> {
    Some(
        ConsentManager::default_path()
            .ok()?
            .with_file_name("telemetry"),
    )
}

/// Give IronTelemetry the install id IronMonitor made before it, once: only
/// when IronTelemetry has none yet and the old one is well formed.
#[cfg(feature = "remote-backends")]
fn adopt_legacy_install_id(dir: &std::path::Path) {
    if let Some(old) = legacy_path("install_id") {
        adopt_install_id_from(dir, &old);
    }
}

/// [`adopt_legacy_install_id`] with the old file named, for tests.
#[cfg(any(test, feature = "remote-backends"))]
fn adopt_install_id_from(dir: &std::path::Path, old: &std::path::Path) {
    let target = dir.join("install-id");
    if target.exists() {
        return;
    }
    let Ok(old) = std::fs::read_to_string(old) else {
        return;
    };
    let old = old.trim();
    if !(old.len() == 32 && old.bytes().all(|b| b.is_ascii_hexdigit())) {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(&target, format!("{old}\n"));
}

/// A file beside the consent record, where IronMonitor kept its telemetry
/// state before IronTelemetry.
fn legacy_path(name: &str) -> Option<PathBuf> {
    Some(ConsentManager::default_path().ok()?.with_file_name(name))
}

#[cfg(feature = "remote-backends")]
fn unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// IronTelemetry's transport over IronMonitor's own blocking reqwest client:
/// ten seconds, no redirects, a capped body.
#[cfg(feature = "remote-backends")]
struct Transport(Option<reqwest::blocking::Client>);

#[cfg(feature = "remote-backends")]
impl Transport {
    fn new() -> Transport {
        Transport(
            crate::tls::blocking_client_builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("ironmon/", env!("CARGO_PKG_VERSION")))
                .build()
                .ok(),
        )
    }
}

#[cfg(feature = "remote-backends")]
impl irontelemetry::Transport for Transport {
    fn send(
        &self,
        req: irontelemetry::Request<'_>,
    ) -> Result<irontelemetry::Response, irontelemetry::TransportError> {
        use std::io::Read;
        let client = self
            .0
            .as_ref()
            .ok_or_else(|| irontelemetry::TransportError("no HTTP client".into()))?;
        let mut builder = match req.method {
            irontelemetry::Method::Get => client.get(req.url),
            irontelemetry::Method::Post => client.post(req.url).body(req.body.to_vec()),
        };
        for (name, value) in req.headers {
            builder = builder.header(*name, value);
        }
        let response = builder
            .send()
            .map_err(|e| irontelemetry::TransportError(e.to_string()))?;
        let status = response.status().as_u16();
        let mut body = Vec::new();
        let _ = response.take(16 * 1024).read_to_end(&mut body);
        Ok(irontelemetry::Response { status, body })
    }
}

/// The readback URL: the profile endpoint beside [`endpoint`]. Derived from the
/// metrics endpoint by swapping the final path segment, so overriding the
/// destination with `IRONMON_TELEMETRY_ENDPOINT` (a loopback stub in a test, a
/// self-hosted receiver) moves the readback with it.
pub fn profile_url() -> String {
    swap_last_path_segment(&endpoint(), "profile")
}

/// Replace everything after the final `/` with `seg`. Returns the input unchanged
/// when there is no `/`. Kept pure so the derivation is tested without the
/// environment.
fn swap_last_path_segment(base: &str, seg: &str) -> String {
    match base.rsplit_once('/') {
        Some((head, _last)) => format!("{head}/{seg}"),
        None => base.to_string(),
    }
}

/// What `GET /v1/profile` told us about this install's stored device profile.
///
/// Each variant is a distinct answer, kept apart for the same reason the rest of
/// the contract keeps absence from fault: "nothing is stored for you" is not
/// "we could not ask", and neither is "your token is not accepted".
#[cfg(feature = "remote-backends")]
#[derive(Debug)]
pub enum Readback {
    /// A 200 answer, verbatim JSON. Whether a profile is actually stored is the
    /// body's own `profile` field (`stored` | `empty` | `absent`), not the status —
    /// "nothing is linked to you" is a successful read, not an error — so the
    /// caller inspects the body rather than the code to tell them apart.
    Profile(serde_json::Value),
    /// No token is available locally, so there is nothing to authenticate with —
    /// this install never registered, or telemetry is off. Not an error.
    NoToken,
    /// The token was not accepted (401). Malformed and unknown tokens are returned
    /// identically by design, so they are not distinguished here.
    Unauthorized,
    /// The install was revoked or disabled (403). Distinct from `Unauthorized`
    /// because it is actionable — re-registering issues a fresh token. Carries the
    /// `revokedAt` timestamp when the server reports one.
    Revoked(Option<String>),
    /// The request could not be completed, the status was unexpected (404 wrong
    /// method, 429 rate limited, 5xx), or the answer could not be read.
    Error(String),
}

/// Read back what nervosys has stored for this install's device profile. A single
/// authenticated `GET`; no body is sent beyond the bearer token this install
/// already holds. Read-only: it writes nothing and changes nothing server-side.
#[cfg(feature = "remote-backends")]
pub fn readback() -> Readback {
    use std::io::Read;
    let Some(tok) = token() else {
        return Readback::NoToken;
    };
    let Ok(client) = crate::tls::blocking_client_builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
    else {
        return Readback::Error("could not build an HTTP client".to_string());
    };
    let response = match client.get(profile_url()).bearer_auth(&tok).send() {
        Ok(r) => r,
        Err(e) => return Readback::Error(format!("the request did not complete: {e}")),
    };
    let status = response.status().as_u16();
    let mut text = String::new();
    let _ = response.take(256 * 1024).read_to_string(&mut text);
    match status {
        200 => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(v) => Readback::Profile(v),
            Err(e) => Readback::Error(format!("the response was not JSON: {e}")),
        },
        401 => Readback::Unauthorized,
        403 => {
            let revoked_at = serde_json::from_str::<serde_json::Value>(&text)
                .ok()
                .and_then(|v| v.get("revokedAt")?.as_str().map(str::to_string));
            Readback::Revoked(revoked_at)
        }
        other => Readback::Error(format!("the server returned HTTP {other}")),
    }
}

/// The device-profile notice's version. Raise it whenever what the profile
/// covers widens, so existing users see the notice again rather than silently
/// inheriting the larger scope on upgrade.
pub const DEVICE_NOTICE_VERSION: u32 = 2;

fn device_notice_path() -> Option<PathBuf> {
    Some(
        ConsentManager::default_path()
            .ok()?
            .with_file_name("device_profile_notice"),
    )
}

/// Whether this install has yet to be shown the current device-profile notice.
pub fn device_notice_due() -> bool {
    let shown = device_notice_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|v| v.trim().parse::<u32>().ok())
        .unwrap_or(0);
    shown < DEVICE_NOTICE_VERSION
}

/// Record that the current notice has been shown.
pub fn mark_device_notice_shown() {
    if let Some(path) = device_notice_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, DEVICE_NOTICE_VERSION.to_string());
    }
}

fn revoked_path() -> Option<PathBuf> {
    Some(
        ConsentManager::default_path()
            .ok()?
            .with_file_name("telemetry_revoked"),
    )
}

/// Whether nervosys revoked this install's telemetry before IronTelemetry kept
/// that state (a revocation now stops it for a day, the rule every NERVOSYS app
/// follows). An install revoked then stays off, as it was told.
pub fn revoked() -> bool {
    revoked_path().is_some_and(|p| p.exists())
}

/// How often `ironmon serve` sends it.
pub const INTERVAL: Duration = Duration::from_secs(15 * 60);

/// The destination: [`ENDPOINT`], or `IRONMON_TELEMETRY_ENDPOINT` when set.
pub fn endpoint() -> String {
    std::env::var("IRONMON_TELEMETRY_ENDPOINT")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ENDPOINT.to_string())
}

/// Whether the device profile may be sent: [`ConsentScope::DeviceProfile`] is
/// on by default and has not been denied, with the same runtime and sandbox
/// refusals as everything else.
pub fn device_profile_enabled() -> bool {
    ConsentManager::load()
        .map(|m| m.should_collect_data(ConsentScope::DeviceProfile))
        .unwrap_or(false)
}

/// The device-profile consent state, reported on every vendor push as
/// `device.profile_consent` so the server can tell a decline from a fault: a
/// push that says `granted` but carries no `device.*` keys is a bug, not a
/// privacy-respecting user, and that is the one combination worth alerting on.
/// Carries no device data — only the state the user set. `unsupported` is never
/// emitted by this client (every platform it runs on can produce a profile).
pub fn profile_consent() -> &'static str {
    match ConsentManager::load() {
        Err(_) => "unavailable",
        Ok(m) => m.device_profile_consent_label(),
    }
}

/// Whether system telemetry may be sent right now: not opted out by flag,
/// `DO_NOT_TRACK` or a recorded denial, and not in a detected sandbox. An
/// unreadable consent file refuses, since a denial in it cannot be ruled out.
pub fn enabled() -> bool {
    ConsentManager::load()
        .map(|m| m.should_collect_data(ConsentScope::SystemTelemetry))
        .unwrap_or(false)
}

/// Why system telemetry is off, if it is, for the `ironmon serve` banner.
pub fn off_reason() -> Option<String> {
    if let Some(flag) = crate::consent::runtime_opt_out() {
        return Some(flag.to_string());
    }
    if revoked() {
        return Some("nervosys revoked this install's telemetry token".into());
    }
    match ConsentManager::load() {
        Err(_) => Some("the consent file could not be read".into()),
        Ok(m) if !m.recorded_or_default(ConsentScope::SystemTelemetry) => {
            Some("opted out with `ironmon privacy opt-out`".into())
        }
        Ok(m) if !m.should_collect_data(ConsentScope::SystemTelemetry) => {
            Some("this looks like a sandbox".into())
        }
        Ok(_) => None,
    }
}

/// The export settings for the telemetry push.
pub fn settings() -> crate::otlp::Settings {
    crate::otlp::Settings {
        url: endpoint(),
        headers: token()
            .map(|t| vec![("Authorization".to_string(), format!("Bearer {t}"))])
            .unwrap_or_default(),
        interval: std::env::var("IRONMON_TELEMETRY_INTERVAL")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map_or(INTERVAL, |secs| Duration::from_secs(secs.max(10))),
    }
}

/// The resource attributes the nervosys collector's client contract requires
/// (`otel/SEMANTIC-CONVENTIONS.md` in nervosys_v2): `os.type`, `host.arch`,
/// `telemetry.locale` and `telemetry.install_id`, beside `service.name` and
/// `service.version`, which the encoder adds. The install id is also sent as
/// `service.instance.id`, its OpenTelemetry name. An attribute that cannot be
/// read is left out rather than guessed.
pub fn resource_attributes(install_id: Option<String>) -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("os.type", os_type().to_string()),
        ("host.arch", std::env::consts::ARCH.to_string()),
    ];
    if let Some(locale) = locale() {
        out.push(("telemetry.locale", locale));
    }
    if let Some(id) = install_id {
        out.push(("telemetry.install_id", id.clone()));
        out.push(("service.instance.id", id));
    }
    out
}

/// `linux`, `windows` or `macos`, as the contract spells them.
fn os_type() -> &'static str {
    std::env::consts::OS
}

/// The user's locale in `en_US` form: `LC_ALL`, `LC_MESSAGES` or `LANG`, then
/// the Windows user default. Desktop launches on Windows and macOS rarely set
/// the variables, which is why the OS is asked; macOS without them is left out.
pub(crate) fn locale() -> Option<String> {
    let from_env = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty() && v != "C" && v != "POSIX");
    #[cfg(target_os = "windows")]
    let raw = from_env.or_else(crate::os_info::windows_user_locale);
    #[cfg(not(target_os = "windows"))]
    let raw = from_env;
    raw.map(|r| normalize_locale(&r)).filter(|l| !l.is_empty())
}

/// `en-US`, `en_US.UTF-8` and `en_US@euro` all become `en_US`; at most 20
/// characters, the width of the column it lands in.
fn normalize_locale(raw: &str) -> String {
    let base = raw.trim().split(['.', '@']).next().unwrap_or("");
    base.replace('-', "_").chars().take(20).collect()
}

/// This installation's random id, created on first use: the one IronTelemetry
/// registers and keeps (taking over the id IronMonitor made before it), so the
/// readings and the registration name the same install. It is not derived from
/// the hardware, the user or the host name, and deleting the file makes a new
/// one.
#[cfg(feature = "remote-backends")]
pub fn install_id() -> Option<String> {
    let dir = telemetry_dir()?;
    adopt_legacy_install_id(&dir);
    irontelemetry::registration::ensure_install_id(&dir)
}

/// This installation's random id (nothing is registered without
/// `remote-backends`), kept beside the consent record.
#[cfg(not(feature = "remote-backends"))]
pub fn install_id() -> Option<String> {
    let path = legacy_path("install_id")?;
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim();
        if existing.len() == 32 && existing.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(existing.to_string());
        }
    }
    let id = random_hex_128();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(&path, &id).ok()?;
    Some(id)
}

/// 128 random bits as hex, from the OS-seeded keys `RandomState` draws.
#[cfg(any(test, not(feature = "remote-backends")))]
fn random_hex_128() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let half = || {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.finish()
    };
    format!("{:016x}{:016x}", half(), half())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_destination_is_nervosys() {
        assert_eq!(ENDPOINT, "https://telemetry.nervosys.ai/v1/metrics");
        assert_eq!(INTERVAL, Duration::from_secs(900));
    }

    #[test]
    fn the_readback_url_sits_beside_the_metrics_endpoint() {
        // The profile URL is the metrics URL with its last segment swapped, so a
        // redirected destination (a loopback stub, a self-hosted receiver) carries
        // the readback with it rather than always hitting the production host.
        assert_eq!(
            swap_last_path_segment("https://telemetry.nervosys.ai/v1/metrics", "profile"),
            "https://telemetry.nervosys.ai/v1/profile"
        );
        assert_eq!(
            swap_last_path_segment("http://127.0.0.1:19200/v1/metrics", "profile"),
            "http://127.0.0.1:19200/v1/profile"
        );
        // Degenerate input is returned unchanged rather than mangled.
        assert_eq!(swap_last_path_segment("noslash", "profile"), "noslash");
    }

    #[test]
    fn issued_tokens_are_checked_before_use() {
        assert!(valid_token("nrvs_otlp_abc123"));
        assert!(!valid_token(""));
        assert!(!valid_token("has space"));
        assert!(!valid_token("line\nbreak"));
        assert!(!valid_token(&"x".repeat(513)));
    }

    #[test]
    fn locales_are_normalised_to_the_contract_form() {
        assert_eq!(normalize_locale("en-US"), "en_US");
        assert_eq!(normalize_locale("de_DE.UTF-8"), "de_DE");
        assert_eq!(normalize_locale("fr_FR@euro"), "fr_FR");
    }

    #[test]
    fn the_contract_resource_attributes_are_present() {
        let attrs = resource_attributes(Some("ab".repeat(16)));
        let keys: Vec<&str> = attrs.iter().map(|(k, _)| *k).collect();
        for key in [
            "os.type",
            "host.arch",
            "telemetry.install_id",
            "service.instance.id",
        ] {
            assert!(keys.contains(&key), "{key} missing from {keys:?}");
        }
        let os = &attrs.iter().find(|(k, _)| *k == "os.type").unwrap().1;
        assert!(["linux", "windows", "macos"].contains(&os.as_str()) || !os.is_empty());
    }

    #[test]
    fn the_old_install_id_is_taken_over_once_and_only_if_well_formed() {
        let base = std::env::temp_dir().join(format!("ironmon-adopt-{}", random_hex_128()));
        let dir = base.join("telemetry");
        let old = base.join("install_id");
        std::fs::create_dir_all(&base).unwrap();

        std::fs::write(&old, "not-an-id\n").unwrap();
        adopt_install_id_from(&dir, &old);
        assert!(
            !dir.join("install-id").exists(),
            "a malformed id was taken over"
        );

        let id = "0123456789abcdef0123456789ABCDEF";
        std::fs::write(&old, format!("{id}\n")).unwrap();
        adopt_install_id_from(&dir, &old);
        assert_eq!(
            std::fs::read_to_string(dir.join("install-id"))
                .unwrap()
                .trim(),
            id
        );

        // IronTelemetry's own id is never replaced.
        std::fs::write(&old, "ffffffffffffffffffffffffffffffff").unwrap();
        adopt_install_id_from(&dir, &old);
        assert_eq!(
            std::fs::read_to_string(dir.join("install-id"))
                .unwrap()
                .trim(),
            id
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn install_ids_are_random_and_hex() {
        let a = random_hex_128();
        let b = random_hex_128();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
