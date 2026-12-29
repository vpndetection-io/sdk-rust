// The shared conformance corpus, generated into testdata/ and
// identical across every VPNDetection SDK. It is embedded rather than read at
// run time so a missing or malformed corpus is a build failure.
#![allow(dead_code)]

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

pub fn load() -> Corpus {
    serde_json::from_str(include_str!("../../testdata/testdata.json")).expect("parsing the corpus")
}

#[derive(Deserialize)]
pub struct Corpus {
    #[serde(rename = "isBogon")]
    pub is_bogon: Vec<BogonCase>,
    #[serde(rename = "ipv4Mapped")]
    pub ipv4_mapped: Vec<MappedCase>,
    #[serde(rename = "ipv6Spellings")]
    pub ipv6_spellings: Vec<SpellingCase>,
    #[serde(rename = "bogonResponse")]
    pub bogon_response: BogonResponse,
    pub lookup: Vec<LookupCase>,
    pub errors: Vec<ErrorCase>,
    pub batch: Vec<BatchCase>,
    pub bogons: Bogons,
    pub middleware: Middleware,
    #[serde(rename = "crawlerAgents")]
    pub crawler_agents: CrawlerAgents,
    pub oauth: Oauth,
    pub vocabulary: Vocabulary,
    #[serde(rename = "baseUrlLogin")]
    pub base_url_login: BaseUrlLogin,
    #[serde(rename = "notAddresses")]
    pub not_addresses: NotAddresses,
    #[serde(rename = "retryAfter")]
    pub retry_after: RetryAfter,
    pub unreadable: Unreadable,
}

/// Text `lookup` refuses with nothing sent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotAddresses {
    pub why: String,
    pub expect: Refusal,
    pub texts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refusal {
    pub kind: String,
    pub retryable: bool,
    pub requests: usize,
    /// What the error's message starts with.
    pub message: String,
}

/// A 429 under each `Retry-After` value, `expect` being `wait`, `backoff` or `quota`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryAfter {
    pub why: String,
    pub status: u16,
    pub body: Value,
    pub cases: Vec<RetryAfterCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetryAfterCase {
    pub value: String,
    pub expect: String,
}

/// 200 bodies that are no answer, and the controls that are.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unreadable {
    pub why: String,
    pub status: u16,
    pub expect: UnreadableExpect,
    pub controls: Vec<Body>,
    pub cases: Vec<Body>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnreadableExpect {
    pub kind: String,
    pub retryable: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    pub name: String,
    pub text: String,
}

impl Corpus {
    pub fn batch_case(&self, name: &str) -> &BatchCase {
        self.batch
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("the corpus has no batch case named {name:?}"))
    }
}

#[derive(Deserialize)]
pub struct MappedCase {
    pub ip: String,
    pub carries: String,
    pub expect: bool,
    pub why: String,
}

/// One IPv6 address and the spellings it arrives in, `carries` being its
/// RFC 5952 text.
#[derive(Deserialize)]
pub struct SpellingCase {
    pub carries: String,
    pub ips: Vec<String>,
    pub why: String,
}

#[derive(Deserialize)]
pub struct BogonCase {
    pub ip: String,
    pub expect: bool,
    pub why: String,
}

/// Every key is read, and one this suite does not know fails to parse, so a
/// member the corpus adds cannot pass here unasserted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BogonResponse {
    pub why: String,
    #[serde(rename = "flagsFalse")]
    pub flags_false: Vec<String>,
    #[serde(rename = "emptyObjects")]
    pub empty_objects: Vec<String>,
    pub location: Value,
    pub asn: Value,
    pub web: Value,
    pub hostname: Value,
    pub company: Value,
    pub abuse: Value,
}

#[derive(Deserialize)]
pub struct LookupCase {
    pub name: String,
    pub status: u16,
    pub body: Value,
    pub expect: LookupExpect,
}

/// Every key is read, and one this suite does not know fails to parse, so an
/// expectation the corpus adds cannot pass here unasserted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookupExpect {
    pub ip: String,
    #[serde(rename = "isBogon")]
    pub is_bogon: bool,
    #[serde(default)]
    pub present: HashMap<String, bool>,
    #[serde(default)]
    pub absent: Vec<String>,
    #[serde(default, rename = "emptyPresent")]
    pub empty_present: Vec<String>,
    pub vpn: Option<Value>,
    pub hosting: Option<Value>,
    pub resproxy: Option<Value>,
    pub mobproxy: Option<Value>,
    pub dcproxy: Option<Value>,
    pub ispproxy: Option<Value>,
    pub pubproxy: Option<Value>,
    pub bot: Option<Value>,
    /// The call raises this error: an answer with `cap_reached` true.
    #[serde(default)]
    pub raises: Option<Raises>,
    /// Members the raised answer must not carry, as dotted wire names.
    #[serde(default, rename = "heldAbsent")]
    pub held_absent: Vec<String>,
    pub location: Option<Value>,
    pub asn: Option<Value>,
    pub carrier: Option<Value>,
    pub satellite: Option<Value>,
    pub ssh: Option<Value>,
    pub smtp: Option<Value>,
    pub web: Option<Value>,
    pub dns_resolver: Option<Value>,
    pub bittorrent: Option<Value>,
    pub company: Option<Value>,
    pub hostname: Option<Value>,
    pub abuse: Option<Value>,
}

#[derive(Deserialize)]
pub struct Raises {
    pub kind: String,
    pub retryable: bool,
    pub status: u16,
}

#[derive(Deserialize)]
pub struct ErrorCase {
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    pub body: Value,
    pub expect: ErrorExpect,
}

#[derive(Deserialize)]
pub struct ErrorExpect {
    pub kind: String,
    pub retryable: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default, rename = "retryAfterSeconds")]
    pub retry_after_seconds: Option<u64>,
}

#[derive(Deserialize)]
pub struct BatchCase {
    pub name: String,
    pub input: Vec<String>,
    /// The body the API serves for each address, where a case serves its own.
    #[serde(default)]
    pub served: HashMap<String, Value>,
    #[serde(default)]
    pub repeat: Option<u32>,
    pub expect: BatchExpect,
}

#[derive(Deserialize)]
pub struct BatchExpect {
    #[serde(default)]
    pub keys: Vec<String>,
    #[serde(rename = "httpRequests")]
    pub http_requests: Option<usize>,
    #[serde(default, rename = "bogonKeys")]
    pub bogon_keys: Vec<String>,
    #[serde(default, rename = "errorKeys")]
    pub error_keys: Vec<String>,
    #[serde(default, rename = "keyCount")]
    pub key_count: Option<usize>,
    #[serde(default, rename = "errorKinds")]
    pub error_kinds: std::collections::HashMap<String, String>,
    #[serde(default, rename = "errorRetryable")]
    pub error_retryable: HashMap<String, bool>,
    #[serde(default, rename = "errorStatus")]
    pub error_status: HashMap<String, u16>,
    /// The `ip` of the answer an entry's error carries as its `result`.
    #[serde(default, rename = "errorResultIp")]
    pub error_result_ip: HashMap<String, String>,
    #[serde(default, rename = "everyCallRaises")]
    pub every_call_raises: bool,
    #[serde(default, rename = "maxTtlSeconds")]
    pub max_ttl_seconds: Option<u64>,
}

#[derive(Deserialize)]
pub struct Bogons {
    pub v4: Vec<String>,
    pub v6: Vec<String>,
}

#[derive(Deserialize)]
pub struct Middleware {
    pub conditions: Vec<ConditionCase>,
    #[serde(rename = "invalidConditions")]
    pub invalid_conditions: Vec<InvalidConditionCase>,
    pub capped: CappedCase,
    #[serde(rename = "quotaSpent")]
    pub quota_spent: QuotaSpentCase,
    #[serde(rename = "bogonWarning")]
    pub bogon_warning: BogonWarningCase,
    #[serde(rename = "failedLookups")]
    pub failed_lookups: FailedLookups,
    #[serde(rename = "noKey")]
    pub no_key: NoKeyCase,
    #[serde(rename = "longAgent")]
    pub long_agent: LongAgentCase,
    #[serde(rename = "forwardedPort")]
    pub forwarded_port: ForwardedPort,
}

/// Addresses a proxy wrote with their port or brackets, and what a middleware
/// looks up for each.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPort {
    pub why: String,
    pub condition: Value,
    pub cases: Vec<ForwardedPortCase>,
    pub expect: ForwardedPortExpect,
    pub private: ForwardedPrivate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPortCase {
    pub name: String,
    pub address: String,
    pub asked: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPortExpect {
    pub blocked: bool,
    pub requests: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ForwardedPrivate {
    pub address: String,
    pub names: String,
    pub requests: usize,
    pub warnings: usize,
}

/// Base URLs whose password ends the host early, and ones that only look it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BaseUrlLogin {
    pub why: String,
    pub refused: Vec<String>,
    pub accepted: Vec<String>,
}

/// Lookups that fail, and what each one is logged as.
#[derive(Deserialize)]
pub struct FailedLookups {
    pub why: String,
    pub condition: Value,
    pub cases: Vec<FailedCase>,
    pub expect: FailedExpect,
}

#[derive(Deserialize)]
pub struct FailedCase {
    pub name: String,
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Value,
    /// `None` for a failure told nowhere.
    pub log: Option<CappedLog>,
}

#[derive(Deserialize)]
pub struct FailedExpect {
    #[serde(rename = "failOpen")]
    pub fail_open: CappedOutcome,
    #[serde(rename = "failClosed")]
    pub fail_closed: CappedOutcome,
}

/// A middleware built with no key, or a blank one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoKeyCase {
    pub why: String,
    pub keys: Vec<Option<String>>,
    pub warnings: usize,
    pub names: String,
}

/// Agents too long to be sent whole.
#[derive(Deserialize)]
pub struct LongAgentCase {
    pub why: String,
    pub ip: String,
    pub condition: Value,
    pub agents: Vec<LongAgent>,
    pub expect: LongAgentExpect,
}

#[derive(Deserialize)]
pub struct LongAgent {
    pub prefix: String,
    pub repeat: String,
    pub times: usize,
    #[serde(rename = "sentBytes")]
    pub sent_bytes: usize,
}

#[derive(Deserialize)]
pub struct LongAgentExpect {
    pub blocked: bool,
    pub requests: usize,
}

/// Client addresses that are not public, all served to one middleware, and how
/// many warnings come of them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BogonWarningCase {
    pub why: String,
    pub ips: Vec<String>,
    pub warnings: usize,
    pub zoned: ZonedCase,
}

/// An address whose zone is text of the visitor's.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ZonedCase {
    pub ip: String,
    pub names: String,
}

/// A spent quota, as the API serves it and the middleware answers it: a 429
/// with no `Retry-After` and no answer.
#[derive(Deserialize)]
pub struct QuotaSpentCase {
    pub why: String,
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Value,
    pub condition: Value,
    pub expect: CappedExpect,
}

/// A capped lookup, as the middleware answers it.
#[derive(Deserialize)]
pub struct CappedCase {
    pub why: String,
    pub body: Value,
    pub condition: Value,
    pub expect: CappedExpect,
}

#[derive(Deserialize)]
pub struct CappedExpect {
    #[serde(rename = "failOpen")]
    pub fail_open: CappedOutcome,
    #[serde(rename = "failClosed")]
    pub fail_closed: CappedOutcome,
    pub log: CappedLog,
}

#[derive(Deserialize)]
pub struct CappedOutcome {
    pub passes: bool,
    #[serde(default)]
    pub attached: Option<bool>,
}

#[derive(Deserialize)]
pub struct CappedLog {
    pub level: String,
    pub names: String,
    #[serde(rename = "atMostPerSeconds")]
    pub at_most_per_seconds: u64,
}

/// The crawler terms an `allow_bots` middleware matches an agent against, and
/// the agents that must and must not match. A key this suite does not know fails
/// to parse.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrawlerAgents {
    pub terms: Vec<String>,
    pub crawlers: Vec<String>,
    pub others: Vec<String>,
}

#[derive(Deserialize)]
pub struct ConditionCase {
    pub name: String,
    pub why: String,
    #[serde(default)]
    pub bogon: Option<String>,
    #[serde(default)]
    pub body: Option<Value>,
    pub condition: Value,
    pub expect: ConditionExpect,
}

#[derive(Deserialize)]
pub struct ConditionExpect {
    pub blocked: bool,
    #[serde(default)]
    pub missing: Vec<String>,
}

#[derive(Deserialize)]
pub struct InvalidConditionCase {
    pub name: String,
    pub why: String,
    pub condition: Value,
}

/// The `oauth` section. `deferred` holds the authorization code flow's
/// vectors, whose form and retry cases join the main ones' loops.
#[derive(Deserialize)]
pub struct Oauth {
    pub endpoints: HashMap<String, OauthEndpoint>,
    #[serde(rename = "noCredential")]
    pub no_credential: NoCredential,
    pub forms: Forms,
    pub responses: OauthResponses,
    pub errors: OauthErrors,
    pub retries: OauthRetries,
    pub poll: Poll,
    pub deferred: Deferred,
    pub register: Register,
}

/// `register`'s vectors, which only a runner that ships it reads.
#[derive(Deserialize)]
pub struct Register {
    pub endpoint: OauthEndpoint,
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub bodies: RegisterCases<RegisterBody>,
    pub refusals: RegisterCases<RegisterCase>,
    pub responses: RegisterCases<ResponseCase>,
    pub unreadable: RegisterCases<Served>,
    pub retries: Vec<RegisterRetry>,
    pub errors: Vec<OauthErrorCase>,
}

#[derive(Deserialize)]
pub struct RegisterCases<T> {
    pub cases: Vec<T>,
}

#[derive(Deserialize)]
pub struct RegisterArgs {
    #[serde(rename = "redirectUris")]
    pub redirect_uris: Vec<String>,
    #[serde(default, rename = "clientName")]
    pub client_name: Option<String>,
}

#[derive(Deserialize)]
pub struct RegisterBody {
    pub name: String,
    pub args: RegisterArgs,
    pub body: Value,
}

#[derive(Deserialize)]
pub struct RegisterCase {
    pub name: String,
    pub args: RegisterArgs,
}

#[derive(Deserialize)]
pub struct RegisterRetry {
    pub name: String,
    pub args: RegisterArgs,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

#[derive(Deserialize)]
pub struct Deferred {
    pub pkce: PkceVector,
    #[serde(rename = "authorizationUrl")]
    pub authorization_url: Vec<AuthorizationUrlCase>,
    pub forms: Vec<FormCase>,
    pub retries: Vec<RetryCase>,
}

#[derive(Deserialize)]
pub struct PkceVector {
    pub verifier: String,
    pub challenge: String,
    pub method: String,
    #[serde(rename = "generatedVerifierPattern")]
    pub generated_verifier_pattern: String,
}

#[derive(Deserialize)]
pub struct AuthorizationUrlCase {
    pub name: String,
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    #[serde(rename = "clientId")]
    pub client_id: String,
    #[serde(rename = "redirectUri")]
    pub redirect_uri: String,
    #[serde(rename = "codeChallenge")]
    pub code_challenge: String,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
    pub expect: String,
}

#[derive(Deserialize)]
pub struct OauthEndpoint {
    pub method: String,
    pub path: String,
}

#[derive(Deserialize)]
pub struct NoCredential {
    #[serde(rename = "apiKey")]
    pub api_key: String,
    #[serde(rename = "forbiddenHeaders")]
    pub forbidden_headers: Vec<String>,
    #[serde(rename = "forbiddenQuery")]
    pub forbidden_query: Vec<String>,
}

#[derive(Deserialize)]
pub struct Forms {
    #[serde(rename = "contentType")]
    pub content_type: String,
    pub cases: Vec<FormCase>,
}

#[derive(Deserialize)]
pub struct FormCase {
    pub name: String,
    pub operation: String,
    pub endpoint: String,
    pub args: OauthArgs,
    pub fields: HashMap<String, String>,
}

#[derive(Deserialize, Default, Clone)]
pub struct OauthArgs {
    #[serde(default, rename = "clientId")]
    pub client_id: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub resource: Option<String>,
    #[serde(default, rename = "deviceCode")]
    pub device_code: Option<String>,
    #[serde(default, rename = "refreshToken")]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default, rename = "codeVerifier")]
    pub code_verifier: Option<String>,
    #[serde(default, rename = "redirectUri")]
    pub redirect_uri: Option<String>,
}

#[derive(Deserialize)]
pub struct OauthResponses {
    pub metadata: Vec<ResponseCase>,
    #[serde(rename = "deviceAuthorization")]
    pub device_authorization: Vec<ResponseCase>,
    pub token: Vec<ResponseCase>,
    pub revoke: Vec<Served>,
}

#[derive(Deserialize)]
pub struct ResponseCase {
    pub name: String,
    #[serde(flatten)]
    pub served: Served,
    pub expect: Members,
}

#[derive(Deserialize)]
pub struct Members {
    pub present: serde_json::Map<String, Value>,
    pub absent: Vec<String>,
}

/// One canned response: `body` is sent as JSON, `rawBody` verbatim.
#[derive(Deserialize, Clone)]
pub struct Served {
    #[serde(default)]
    pub name: String,
    pub status: u16,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default, rename = "rawBody")]
    pub raw_body: Option<String>,
}

impl Served {
    pub fn text(&self) -> String {
        match (&self.raw_body, &self.body) {
            (Some(raw), _) => raw.clone(),
            (None, Some(body)) => body.to_string(),
            (None, None) => String::new(),
        }
    }
}

#[derive(Deserialize)]
pub struct OauthErrors {
    pub cases: Vec<OauthErrorCase>,
}

#[derive(Deserialize)]
pub struct OauthErrorCase {
    pub name: String,
    #[serde(flatten)]
    pub served: Served,
    pub expect: OauthExpect,
}

/// What an OAuth failure must look like. A member the corpus leaves out is not
/// asserted; one it sets to null must be absent.
#[derive(Deserialize, Default)]
pub struct OauthExpect {
    #[serde(default, rename = "type", alias = "outcome")]
    pub outcome: String,
    #[serde(default, rename = "errorCode")]
    pub error_code: Option<String>,
    #[serde(default, rename = "errorDescription", deserialize_with = "stated")]
    pub error_description: Option<Option<String>>,
    #[serde(default, deserialize_with = "stated")]
    pub status: Option<Option<u16>>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub retryable: Option<bool>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub requests: Option<usize>,
    #[serde(default)]
    pub waits: Vec<u64>,
    #[serde(default)]
    pub token: Option<serde_json::Map<String, Value>>,
}

#[derive(Deserialize)]
pub struct OauthRetries {
    pub cases: Vec<RetryCase>,
}

#[derive(Deserialize)]
pub struct RetryCase {
    pub name: String,
    pub operation: String,
    pub args: OauthArgs,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

#[derive(Deserialize)]
pub struct Poll {
    pub cases: Vec<PollCase>,
}

#[derive(Deserialize)]
pub struct PollCase {
    pub name: String,
    #[serde(rename = "clientId")]
    pub client_id: String,
    pub device: Value,
    pub responses: Vec<Served>,
    pub expect: OauthExpect,
}

/// Tells a member set to null (`Some(None)`) from one left out (`None`).
fn stated<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Answers carrying a vocabulary value no published list holds, each handed
/// back as served. An `expect` key is a path of wire names through the answer.
#[derive(Deserialize)]
pub struct Vocabulary {
    pub cases: Vec<VocabularyCase>,
}

#[derive(Deserialize)]
pub struct VocabularyCase {
    pub name: String,
    pub call: String,
    /// What a `lookup` case asks about.
    #[serde(default)]
    pub target: Option<String>,
    pub answer: Value,
    pub expect: serde_json::Map<String, Value>,
}
