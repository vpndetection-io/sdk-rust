//! The framework-agnostic half of a web middleware: resolve a client address,
//! classify it, and decide whether the condition matched.
//!
//! An adapter - [`vpndetection-axum`](https://crates.io/crates/vpndetection-axum)
//! is the one we publish - keeps only the parts that are genuinely
//! framework-shaped and shares everything here, so the shared conformance
//! corpus is asserted once for Rust rather than once per framework.
//!
//! Blocking is opt-in. Without a [`Options::block_condition`] this only
//! enriches: every request carries a [`Lookup`] and what it means is the
//! application's decision.

mod condition;
mod crawlers;
mod selectors;

use std::collections::HashSet;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::Value as Json;

pub use condition::{Bound, Condition, ConditionError, Conditions, Value, from_json};
use selectors::without_port;
pub use selectors::{IpSelector, RequestView, framework_ip, header, xff};

use crate::bogon::{canonical, without_zone};
use crate::error::CAPPED_MESSAGE;
use crate::{Client, Error, ErrorKind, LookupOptions, Verdict, is_bogon};

/// Defaults set for a request path rather than for a script: failing open
/// quickly beats holding a visitor while we try again.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(2500);
pub const DEFAULT_RETRIES: u32 = 0;

/// The most crawler agents one address is looked up with while it is
/// remembered, which is an hour from its first.
pub const MAX_AGENTS_PER_ADDRESS: usize = 4;

/// The most of a `User-Agent` the API reads, in bytes.
const AGENT_BYTES: usize = 1024;

/// How long an address's crawler agents are remembered: the client's default
/// cache TTL.
const AGENTS_TTL: Duration = Duration::from_secs(60 * 60);

/// How many addresses are remembered at once.
const AGENTS_ADDRESSES: u64 = 10_000;

/// What the warning of a client address that is not public is remembered under.
/// Its message names the address, which a visitor writing a header the selector
/// trusts can change on every request.
const NOT_PUBLIC: &str = "not a public address";

/// What a middleware built with no key, and no client of the caller's, says.
const NO_KEY: &str = "no API key: set Options::api_key to a key from https://app.vpndetection.io. \
    Without one a block condition may never match.";

/// How often each kind of failed lookup is logged, at most, per middleware.
const LOG_EVERY: Duration = Duration::from_secs(60);

/// Whether a `User-Agent` names a crawler, the only kind of agent whose verdict
/// can be `verified` or `spoofed`. It errs toward a match, which costs a lookup.
pub fn names_crawler(agent: &str) -> bool {
    let lower = agent.to_ascii_lowercase();
    crawlers::CRAWLER_TERMS.iter().any(|term| lower.contains(term))
}

/// What to do when a condition names a member the plan does not serve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnMissingField {
    #[default]
    Warn,
    Fail,
    Ignore,
}

/// Where warnings and errors go. Defaults to `eprintln!`.
pub type Warn = Arc<dyn Fn(&str) + Send + Sync>;

/// How a middleware behaves.
///
/// Everything is optional, though you will want an [`Options::api_key`]: a free
/// key answers the core answer on its organization's quota, while the hosting,
/// CDN and proxy flags, `is_bot` and the AS's `type` come with a plan that
/// answers them. A condition on a field the key's answer leaves out is reported
/// missing by its path, never matched.
///
/// A spent quota is a failed lookup here, as is a capped answer (one whose
/// `cap_reached` is true, none today): the client raises a `quota_exceeded`
/// error, so the request is let through with nothing attached and no condition
/// is evaluated, or refused with [`Options::fail_closed`]. Either is logged as
/// an error, naming `quota_exceeded`, at most once a minute per middleware
/// ([`Options::on_error`]), so a site whose key ran out hears of it.
///
/// Every other failed lookup is let through or refused the same way, and logged
/// as the same kind of line: `unauthorized` and `forbidden` as an error,
/// `network`, `server_error` and `rate_limited` as a warning
/// ([`Options::on_warn`]), each at most once a minute. A `bad_request` is not
/// logged, since a visitor can cause one, but for a `404`: the API answers no
/// address with one, so the base URL names no lookup API, which is an error.
#[derive(Clone)]
#[non_exhaustive]
pub struct Options {
    /// An existing client to use. Prefer this if you already hold one: two
    /// clients mean two caches, and a cache is per instance because two keys
    /// can be on different plans and entitled to different fields.
    pub client: Option<Client>,

    pub api_key: Option<String>,

    /// A user and password written into it are sent where no
    /// [`Options::api_key`] is set, as [`crate::ClientBuilder::base_url`] says.
    pub base_url: Option<String>,

    /// How long a lookup may hold the request. Ignored when `client` is set.
    pub timeout: Duration,

    /// Retry attempts for a transient failure. Ignored when `client` is set.
    pub retries: u32,

    /// How the client address is decided. Defaults to the framework's own
    /// accessor.
    pub ip_selector: Option<IpSelector>,

    /// What to block on. Leave this unset to only enrich the request.
    /// An empty list is a configuration error.
    pub block_condition: Option<Conditions>,

    /// Block when the lookup itself fails, a capped one included. Our outage
    /// should not become yours.
    pub fail_closed: bool,

    /// Send the request's own `User-Agent` header with its lookup when it
    /// names a crawler, and never refuse a request whose answer's `user_agent`
    /// verdict is `verified`, whatever [`Options::block_condition`] matches; the
    /// answer is still attached. Any other agent, or none, is not sent, since its
    /// verdict could only be `not_bot`. Only its first 1024 bytes are sent, as
    /// much as the API reads. Nor is any sent unless the selector
    /// answers a public address, written with no zone and nothing else. One
    /// address is looked up with at most
    /// [`MAX_AGENTS_PER_ADDRESS`] crawler agents an hour: past those its lookup
    /// sends none, and a request passes as a crawler only where the answer's
    /// `bot.verified` is true. A free key is never answered a verdict, so nothing
    /// is let through and [`Options::on_missing_field`] says so once. Off by
    /// default, so the cache holds one answer per address rather than one per
    /// agent.
    pub allow_bots: bool,

    pub on_missing_field: OnMissingField,

    /// Where a warning goes: a setup mistake, said once, and a lookup that failed
    /// as `network`, `server_error` or `rate_limited`, at most once a minute.
    /// Defaults to `eprintln!`.
    pub on_warn: Option<Warn>,

    /// Where an error goes: a lookup that raised `quota_exceeded` (a spent
    /// quota or a capped answer), one whose key was refused (`unauthorized`,
    /// `forbidden`), and one answered `404`, a base URL that names no lookup
    /// API. The spent quota's line is said at most once a minute per middleware,
    /// and the other two share a once-a-minute clock. Defaults to `eprintln!`.
    pub on_error: Option<Warn>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            client: None,
            api_key: None,
            base_url: None,
            timeout: DEFAULT_TIMEOUT,
            retries: DEFAULT_RETRIES,
            ip_selector: None,
            block_condition: None,
            fail_closed: false,
            allow_bots: false,
            on_missing_field: OnMissingField::default(),
            on_warn: None,
            on_error: None,
        }
    }
}

impl Options {
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    #[must_use]
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    #[must_use]
    pub fn client(mut self, client: Client) -> Self {
        self.client = Some(client);
        self
    }

    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub fn retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    #[must_use]
    pub fn ip_selector(mut self, selector: IpSelector) -> Self {
        self.ip_selector = Some(selector);
        self
    }

    #[must_use]
    pub fn block_condition(mut self, conditions: impl Into<Conditions>) -> Self {
        self.block_condition = Some(conditions.into());
        self
    }

    #[must_use]
    pub fn fail_closed(mut self, fail_closed: bool) -> Self {
        self.fail_closed = fail_closed;
        self
    }

    #[must_use]
    pub fn allow_bots(mut self, allow_bots: bool) -> Self {
        self.allow_bots = allow_bots;
        self
    }

    #[must_use]
    pub fn on_missing_field(mut self, on: OnMissingField) -> Self {
        self.on_missing_field = on;
        self
    }

    #[must_use]
    pub fn on_warn(mut self, warn: Warn) -> Self {
        self.on_warn = Some(warn);
        self
    }

    #[must_use]
    pub fn on_error(mut self, error: Warn) -> Self {
        self.on_error = Some(error);
        self
    }
}

/// What a middleware attached to the request, whether or not it succeeded.
#[derive(Debug, Clone)]
pub struct Lookup {
    /// Whether the condition matched. Always false when none was configured.
    pub blocked: bool,

    /// The address that was classified, as the selector resolved it, less any
    /// port or brackets a proxy wrote around it.
    pub ip: Option<String>,

    /// The answer. `None` when the lookup failed.
    pub result: Option<crate::Lookup>,

    /// Why the lookup failed. `None` when it succeeded.
    pub error: Option<Arc<Error>>,
}

/// Classifies one request and answers what the adapter should do with it.
#[derive(Clone)]
pub struct Core {
    client: Client,
    selector: IpSelector,
    condition: Option<Conditions>,
    fail_closed: bool,
    agents: Option<Agents>,
    on_missing_field: OnMissingField,
    on_warn: Option<Warn>,
    warned: Arc<Mutex<HashSet<String>>>,
    on_error: Option<Warn>,
    /// When a `quota_exceeded`, a refused key and a passing failure were last
    /// logged, each on its own clock, shared by every clone.
    quota_logged: Clock,
    key_logged: Clock,
    failure_logged: Clock,
}

/// When a line of one kind was last logged.
type Clock = Arc<Mutex<Option<Instant>>>;

impl Core {
    /// Refuses a condition that constrains nothing, holds a NaN or writes a
    /// bound as a nested [`Condition`], and builds a client when none was
    /// passed, warning once where that one has no API key.
    pub fn new(options: Options) -> Result<Self, Error> {
        if let Some(condition) = &options.block_condition {
            condition::validate(condition).map_err(|e| Error::Config(e.into_message()))?;
        }
        let keyless = options.client.is_none()
            && options.api_key.as_deref().is_none_or(|key| key.trim().is_empty());
        let client = match options.client {
            Some(client) => client,
            None => {
                // Through the SDK's own option, not a reqwest client built with
                // `.timeout()`: the SDK sets every API request's deadline itself,
                // and a per-request deadline overrides the client's.
                let mut builder =
                    Client::builder().retries(options.retries).timeout(options.timeout);
                if let Some(key) = options.api_key {
                    builder = builder.api_key(key);
                }
                if let Some(url) = options.base_url {
                    builder = builder.base_url(url);
                }
                builder.build()?
            }
        };
        let core = Self {
            client,
            selector: options.ip_selector.unwrap_or_else(selectors::framework_ip),
            condition: options.block_condition,
            fail_closed: options.fail_closed,
            agents: options.allow_bots.then(Agents::new),
            on_missing_field: options.on_missing_field,
            on_warn: options.on_warn,
            warned: Arc::new(Mutex::new(HashSet::new())),
            on_error: options.on_error,
            quota_logged: Clock::default(),
            key_logged: Clock::default(),
            failure_logged: Clock::default(),
        };
        if keyless {
            core.warn(NO_KEY);
        }
        Ok(core)
    }

    /// Whether a condition was configured at all.
    pub fn blocking(&self) -> bool {
        self.condition.is_some()
    }

    /// Classify one request.
    ///
    /// A failed LOOKUP is not an error here: it lands on [`Lookup::error`] and
    /// the request is let through, or refused with [`Options::fail_closed`]. A
    /// capped lookup is a failed one, [`Error::Capped`] on [`Lookup::error`]
    /// with nothing attached and no condition evaluated. What CAN fail is a misconfiguration - a
    /// condition naming a member the plan does not serve, with
    /// [`OnMissingField::Fail`].
    pub async fn evaluate(&self, view: &RequestView<'_>) -> Result<Lookup, ConditionError> {
        let answered = (self.selector)(view).unwrap_or_default();
        let ip = without_port(answered.trim()).into_owned();
        if ip.is_empty() {
            self.warn(
                "could not resolve a client address from this request; pass an ip_selector \
                 that knows where yours comes from",
            );
            return Ok(Lookup {
                blocked: self.fail_closed,
                ip: None,
                result: None,
                error: Some(Arc::new(Error::Config("no client address on the request".to_owned()))),
            });
        }
        if is_bogon(&ip) {
            // Expected in local development. Anywhere else it means a proxy
            // sits in front and its own address is what reached us. The zone
            // is left out: any text may follow its `%`, a visitor's included.
            self.warn_once(
                NOT_PUBLIC,
                &format!(
                    "resolved the client address as {}, which is not a public address. If this \
                     application runs behind a proxy or load balancer, pass an ip_selector that \
                     reads the address your edge writes: header(...) or xff(...).",
                    without_zone(&ip)
                ),
            );
        }

        let mut lookup = LookupOptions::new();
        let claim = match &self.agents {
            Some(agents) => agents.claim(&ip, (view.header)("user-agent").as_deref()).await,
            None => None,
        };
        let agent = match &claim {
            Some(Claim::Sent(agent)) => Some(agent),
            _ => None,
        };
        if let Some(agent) = agent {
            lookup = lookup.user_agent(agent.clone());
        }
        let served = match self.client.lookup_served(&ip, lookup).await {
            Ok(served) => served,
            Err(error) => {
                self.log_failed_lookup(Instant::now(), &ip, &error);
                return Ok(Lookup {
                    blocked: self.fail_closed,
                    ip: Some(ip),
                    result: None,
                    error: Some(Arc::new(error)),
                });
            }
        };

        let result = &served.lookup;
        if agent.is_some() && !result.is_bogon && result.user_agent.is_none() {
            self.report(
                "allow_bots sent the request's user agent, and the answer carries no user_agent \
                 verdict, so no crawler is let through: a free key is never answered one"
                    .to_owned(),
            )?;
        }
        let verified = match &claim {
            Some(Claim::Sent(_)) => {
                result.user_agent.as_ref().is_some_and(|ua| ua.verdict == Verdict::Verified)
            }
            Some(Claim::PastBound) => {
                result.bot.as_ref().is_some_and(|bot| bot.verified == Some(true))
            }
            None => false,
        };

        let blocked = match &self.condition {
            None => false,
            Some(_) if verified => false,
            Some(condition) => {
                // Only rendered when a condition exists: matching is by WIRE
                // name, and rendering it for every request that never had a
                // policy would be pure cost.
                let answer = serde_json::to_value(&result.answer).unwrap_or(Json::Null);
                // A request that sent no agent has no verdict to lack, whatever the plan serves.
                let unsent: &[&str] =
                    if self.agents.is_some() && agent.is_none() { &["user_agent"] } else { &[] };
                // A bogon is answered locally, with every member but a verdict, which no plan explains.
                if !result.is_bogon {
                    self.report_missing(condition, &answer, unsent)?;
                }
                condition::matches(condition, &answer)
            }
        };
        Ok(Lookup { blocked, ip: Some(ip), result: Some(served.lookup), error: None })
    }

    fn report_missing(
        &self,
        condition: &[Condition],
        answer: &Json,
        unsent: &[&str],
    ) -> Result<(), ConditionError> {
        if self.on_missing_field == OnMissingField::Ignore {
            return Ok(());
        }
        let mut missing = condition::missing_members(condition, answer);
        missing.retain(|member| !unsent.contains(&member.as_str()));
        if missing.is_empty() {
            return Ok(());
        }
        self.report(format!(
            "block_condition names {}, which your plan does not include, so those terms can \
             never match. An absent member means \"not in your plan\", not \"checked, and no\".",
            missing.join(", ")
        ))
    }

    /// Says what the plan does not serve as [`OnMissingField`] asks: an error,
    /// a warning once, or nothing.
    fn report(&self, message: String) -> Result<(), ConditionError> {
        match self.on_missing_field {
            OnMissingField::Ignore => return Ok(()),
            OnMissingField::Fail => return Err(ConditionError::new(message)),
            OnMissingField::Warn => {}
        }
        self.warn(&message);
        Ok(())
    }

    /// Logs a failed lookup, which otherwise passes in silence: a spent quota or
    /// a refused key as an error, a failure that passes by itself as a warning,
    /// each on a clock of its own, at most once a minute. The lines of the last
    /// two name the kind and hold no text of the answer or of the request. A bad
    /// request is a visitor's to cause, so it is told nowhere, but for a 404.
    fn log_failed_lookup(&self, now: Instant, ip: &str, error: &Error) {
        let kind = error.kind();
        match kind {
            ErrorKind::QuotaExceeded => self.log_quota_exceeded(now, error),
            // The API answers no address with a 404, so this is a base URL that
            // names no lookup API. A zoned address is sent with its zone, free
            // text a visitor may write, and a gateway may answer that path 404.
            ErrorKind::BadRequest if error.status() == Some(404) && !ip.contains('%') => {
                if due(&self.key_logged, now) {
                    self.log_error(&format!(
                        "a lookup failed as {kind} (HTTP 404): the base URL names no lookup API, \
                         so check it. While it lasts, {}.",
                        self.outcome()
                    ));
                }
            }
            ErrorKind::Unauthorized | ErrorKind::Forbidden => {
                if due(&self.key_logged, now) {
                    self.log_error(&format!(
                        "a lookup failed as {kind}, so check the API key. While it lasts, {}.",
                        self.outcome()
                    ));
                }
            }
            ErrorKind::Network | ErrorKind::ServerError | ErrorKind::RateLimited => {
                if due(&self.failure_logged, now) {
                    self.log_warning(&format!(
                        "a lookup failed as {kind}. While it lasts, {}.",
                        self.outcome()
                    ));
                }
            }
            ErrorKind::BadRequest | ErrorKind::Io => {}
        }
    }

    /// Logs a lookup that raised `quota_exceeded`, a capped answer or a spent
    /// quota's 429, as an error, unless one was logged within the last minute:
    /// every request of an organization past its quota raises it, and one line
    /// a minute is the loud signal a site that fails open gets.
    fn log_quota_exceeded(&self, now: Instant, error: &Error) {
        if !due(&self.quota_logged, now) {
            return;
        }
        let outcome = self.outcome();
        let message = match error {
            Error::Capped { .. } => {
                format!(
                    "a lookup raised quota_exceeded: {CAPPED_MESSAGE}. While it lasts, {outcome}."
                )
            }
            _ => format!(
                "a lookup raised quota_exceeded. While it lasts, {outcome}. The API said{}: {}",
                error.status().map(|status| format!(" (HTTP {status})")).unwrap_or_default(),
                error.message()
            ),
        };
        self.log_error(&message);
    }

    /// What becomes of a request whose lookup failed.
    fn outcome(&self) -> &'static str {
        if self.fail_closed {
            "requests are refused"
        } else {
            "requests are let through with no answer attached"
        }
    }

    fn log_error(&self, message: &str) {
        match &self.on_error {
            Some(error) => error(message),
            None => eprintln!("[vpndetection] error: {message}"),
        }
    }

    fn log_warning(&self, message: &str) {
        match &self.on_warn {
            Some(warn) => warn(message),
            None => eprintln!("[vpndetection] {message}"),
        }
    }

    // A misconfiguration is the same on every request, so saying so once is a
    // warning and saying so a million times is an outage of its own.
    fn warn(&self, message: &str) {
        self.warn_once(message, message);
    }

    /// [`Core::warn`], remembered under `key` rather than the message.
    fn warn_once(&self, key: &str, message: &str) {
        let fresh = match self.warned.lock() {
            Ok(mut seen) => seen.insert(key.to_owned()),
            Err(_) => false,
        };
        if fresh {
            self.log_warning(message);
        }
    }
}

/// Whether a minute has passed since `clock` last let a line through, which this
/// call then counts.
fn due(clock: &Clock, now: Instant) -> bool {
    let Ok(mut last) = clock.lock() else { return false };
    let due = last.is_none_or(|at| now.saturating_duration_since(at) >= LOG_EVERY);
    if due {
        *last = Some(now);
    }
    due
}

/// What a request's crawler agent comes to.
enum Claim {
    /// The agent the lookup sends.
    Sent(String),
    /// The address already has [`MAX_AGENTS_PER_ADDRESS`] other agents, so the
    /// lookup sends none.
    PastBound,
}

/// The crawler agents each address was looked up with. Only a crawler's agent is
/// sent, and an address claiming more than [`MAX_AGENTS_PER_ADDRESS`] of them in
/// an hour sends none past those, so a visitor inventing an agent per request
/// spends at most that many lookups.
///
/// An agent is kept as a hash under a key drawn per process, so a long one costs
/// eight bytes and no agent can be made to collide with another.
#[derive(Clone)]
struct Agents {
    seen: moka::future::Cache<String, Arc<Mutex<Vec<u64>>>>,
    hasher: RandomState,
}

impl Agents {
    fn new() -> Self {
        // An entry is written once, when the address sends its first agent, and
        // later agents go into its list: a rewrite would restart the hour.
        let seen = moka::future::Cache::builder()
            .max_capacity(AGENTS_ADDRESSES)
            .time_to_live(AGENTS_TTL)
            .build();
        Self { seen, hasher: RandomState::new() }
    }

    /// What this request's agent comes to, or `None` when it names no crawler
    /// or `ip` is no public address.
    async fn claim(&self, ip: &str, header: Option<&str>) -> Option<Claim> {
        let agent = header.map(|h| as_read(h.trim())).filter(|agent| names_crawler(agent))?;
        let address = public_address(ip)?;
        let known = self.seen.get_with(address, async { Arc::default() }).await;
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        let hash = self.hasher.hash_one(agent);
        if known.contains(&hash) {
            return Some(Claim::Sent(agent.to_owned()));
        }
        if known.len() >= MAX_AGENTS_PER_ADDRESS {
            return Some(Claim::PastBound);
        }
        known.push(hash);
        Some(Claim::Sent(agent.to_owned()))
    }
}

/// What the API reads of an agent. Sent whole, a long one made a URL too long to
/// be served, so the lookup failed and the request was let through.
fn as_read(agent: &str) -> &str {
    let mut end = agent.len().min(AGENT_BYTES);
    while !agent.is_char_boundary(end) {
        end -= 1;
    }
    &agent[..end]
}

/// The text a public address's agents are remembered under: the one the client
/// sends it as, so every spelling of it shares one bound. `None` for anything
/// else. A bogon's agent is never sent, and a zoned address or other text is no
/// address, which a visitor writing a header the selector trusts could change to
/// earn four more agents each time, or lengthen to have it all kept.
fn public_address(ip: &str) -> Option<String> {
    if ip.parse::<IpAddr>().is_err() || is_bogon(ip) {
        return None;
    }
    Some(canonical(ip).into_owned())
}

#[cfg(test)]
mod tests;
