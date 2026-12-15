//! The staging fixtures the test files share: which plan tiers this run can
//! observe, one client and one answer per tier, and the shape rules that hold
//! whatever the plan.
//!
//! Every lookup goes through [`recorder::Recorder`], a recording reverse proxy
//! in front of staging, because reqwest offers no seam of its own and two of the
//! things that have to be proved here are about the REQUEST rather than the
//! answer: that the key reached the wire, and that it did not travel any
//! further than the API.

pub mod recorder;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use recorder::{Fact, Recorder};
use serde_json::Value;
use vpndetection::{Client, ErrorKind, Lookup};

/// The deployment these tests run against, reached through the client's own
/// base-URL option, which is what makes that option worth testing.
pub const STAGING: &str = "https://api-staging.vpndetection.io";

/// A stable VPN address, and the one the README teaches.
pub const PROBE: &str = "45.83.91.1";

const RUNG_COUNT: usize = 5;

/// Ascending, one rung per plan tier. `widens` is what a rung promises against
/// whichever observable rung sits below it: the first paid tier serves strictly
/// more than no key; each paid plan answers its tier's fields, but a higher paid
/// tier need only keep what the one under it serves. The free rung's key is on the
/// free plan: its answer is the core answer on its organization's quota, with no
/// paid field, and past the quota each lookup is a 429, so it promises nothing
/// and is never the rung a later one is compared against.
///
/// Field COUNTS are deliberately absent. Pinning "starter answers seven fields"
/// turns a pricing change into a red SDK build; the relation between the tiers
/// is what the client actually has to keep.
pub const RUNGS: [Rung; RUNG_COUNT] = [
    Rung { tier: "unauth", secret: None, widens: false },
    Rung { tier: "free", secret: Some("VPNDETECTION_STAGING_KEY_FREE"), widens: false },
    Rung { tier: "starter", secret: Some("VPNDETECTION_STAGING_KEY_STARTER"), widens: true },
    Rung { tier: "scale", secret: Some("VPNDETECTION_STAGING_KEY_SCALE"), widens: false },
    Rung { tier: "max", secret: Some("VPNDETECTION_STAGING_KEY_MAX"), widens: false },
];

pub struct Rung {
    pub tier: &'static str,
    pub secret: Option<&'static str>,
    pub widens: bool,
}

impl Rung {
    /// This rung's key, or `None` when it cannot be exercised.
    ///
    /// Empty counts as absent: Actions interpolates a secret that does not exist
    /// to an EMPTY STRING rather than leaving the variable unset, and a client
    /// built with an empty key sends no authorization header at all, so an empty
    /// key runs as a second unauthenticated client and every comparison against
    /// it is vacuously true.
    pub fn key(&self) -> Option<String> {
        let name = self.secret?;
        std::env::var(name).ok().map(|key| key.trim().to_owned()).filter(|key| !key.is_empty())
    }

    /// A reason, or `None` when this tier can be exercised.
    pub fn skip_reason(&self) -> Option<String> {
        match self.secret {
            Some(name) if self.key().is_none() => {
                Some(format!("{name} is not set, so the {} tier cannot be exercised", self.tier))
            }
            _ => None,
        }
    }
}

/// Rust's test harness has no skip, so a tier without a key says so and passes.
/// Printed rather than silent: a suite that quietly tests nothing is the exact
/// failure this crate exists to prevent, and `run.sh` passes `--nocapture` so
/// the line lands in the log.
#[macro_export]
macro_rules! skip_unless {
    ($reason:expr) => {
        if let Some(reason) = $reason {
            println!("SKIPPED: {reason}");
            return;
        }
    };
}

/// The rungs a run can actually observe, in ascending order.
pub fn observable() -> Vec<&'static Rung> {
    RUNGS.iter().filter(|rung| rung.skip_reason().is_none()).collect()
}

/// The ladder needs two rungs to say anything. The unauthenticated one is always
/// there, so this only fires when no tier secret at all is configured.
pub fn ladder_skip() -> Option<String> {
    match observable().len() {
        0 | 1 => Some("no tier secret is set, so there is no ladder to compare".to_owned()),
        _ => None,
    }
}

pub fn max_rung() -> &'static Rung {
    &RUNGS[RUNG_COUNT - 1]
}

/// One lookup per tier for the whole binary. The client caches, so a second
/// reader of the same tier would cost no request either, but a fixture also
/// carries what the wire said, which the client does not keep.
static ANSWERS: [tokio::sync::OnceCell<Answer>; RUNG_COUNT] =
    [const { tokio::sync::OnceCell::const_new() }; RUNG_COUNT];

pub struct Answer {
    pub tier: &'static str,
    pub widens: bool,
    /// The answer. A capped one is read off the `quota_exceeded` its lookup
    /// raised, and `raised` says so.
    pub result: Lookup,
    pub raised: bool,
    /// The answer as it came off the wire. The client keeps the decoded result;
    /// a field the pinned spec does not model is only visible here.
    pub wire: BTreeMap<String, Value>,
    pub facts: Vec<Fact>,
}

impl Answer {
    /// An answer marked `cap_reached`, which no plan sends today: the API
    /// refuses a key past its quota with a 429 instead. Only such an answer
    /// leaves out `is_vpn`, which a lower rung serves.
    pub fn capped(&self) -> bool {
        self.wire.get("cap_reached").and_then(Value::as_bool) == Some(true)
    }
}

pub async fn answer_for(rung: &'static Rung) -> &'static Answer {
    let index = RUNGS.iter().position(|r| r.tier == rung.tier).expect("an unknown rung");
    ANSWERS[index].get_or_init(|| look_up(rung)).await
}

async fn look_up(rung: &'static Rung) -> Answer {
    let (client, recorder) = client_for(rung).await;
    // An answer marked `cap_reached` raises quota_exceeded carrying it: that
    // answer is what is read. A 429 past a quota carries no answer and fails here.
    let (result, raised) = match client.lookup(PROBE).await {
        Ok(result) => (result, false),
        Err(err) if err.kind() == ErrorKind::QuotaExceeded && err.result().is_some() => {
            let result = err.result().expect("a capped answer").clone();
            assert_eq!(result.cap_reached, Some(true), "{}: the raised answer's flag", rung.tier);
            assert!(!err.retryable(), "{}: a capped answer is never retried", rung.tier);
            assert_eq!(err.status(), Some(200), "{}: a capped answer's status", rung.tier);
            (result, true)
        }
        Err(err) => panic!("{}: lookup({PROBE}): {err}", rung.tier),
    };

    let wire = recorder
        .json_body(&format!("/{PROBE}"))
        .unwrap_or_else(|| panic!("{}: no JSON answer was captured for {PROBE}", rung.tier));
    let wire: BTreeMap<String, Value> =
        serde_json::from_value(wire).expect("the answer is a JSON object");

    // Checked HERE rather than in one test, so no comparison anywhere can be made
    // against a tier that silently ran unauthenticated: an unsent key answers the
    // keyless shape, which satisfies every containment check vacuously.
    if rung.secret.is_some() {
        assert!(recorder.carried_key(), "{}: the key never reached the wire", rung.tier);
    }
    Answer { tier: rung.tier, widens: rung.widens, result, raised, wire, facts: recorder.facts() }
}

/// A client of this tier, and the recorder standing in front of it. A client per
/// caller, so one test's request record cannot be read through another's.
pub async fn client_for(rung: &Rung) -> (Client, Arc<Recorder>) {
    let key = rung.key();
    let recorder = Recorder::start(STAGING, key.clone()).await;
    let mut builder = Client::builder().base_url(&recorder.base_url);
    if let Some(key) = key {
        builder = builder.api_key(key);
    }
    (builder.build().expect("building the client"), recorder)
}

/// One entry per dataset the API answers about. `required` is what a POPULATED
/// detail object carries on every tier; `optional` is the max-only remainder,
/// which is absent rather than empty on a lower plan.
pub const MEMBERS: [(&str, Detail); 16] = [
    (
        "vpn",
        Detail { required: &["provider", "provider_name", "last_seen"], optional: &["confidence"] },
    ),
    ("hosting", Detail { required: CLASS_KEYS, optional: &[] }),
    ("relay", Detail { required: CLASS_KEYS, optional: &[] }),
    ("tor", Detail { required: CLASS_KEYS, optional: &[] }),
    ("cdn", Detail { required: CLASS_KEYS, optional: &[] }),
    (
        "bot",
        Detail {
            required: &[
                "provider",
                "provider_name",
                "agents",
                "categories",
                "verified",
                "identity",
                "verified_by",
                "confidence",
                "first_seen",
                "last_seen",
            ],
            optional: &[],
        },
    ),
    ("resproxy", Detail { required: PROXY_KEYS, optional: &[] }),
    ("dcproxy", Detail { required: PROXY_KEYS, optional: &[] }),
    ("mobproxy", Detail { required: PROXY_KEYS, optional: &[] }),
    ("ispproxy", Detail { required: ISPPROXY_KEYS, optional: &[] }),
    (
        "carrier",
        Detail { required: &["name", "mcc", "mnc", "country", "confidence"], optional: &[] },
    ),
    (
        "satellite",
        Detail {
            required: &[
                "provider",
                "provider_name",
                "orbit",
                "segment",
                "country",
                "asn",
                "confidence",
            ],
            optional: &[],
        },
    ),
    (
        "ssh",
        Detail {
            required: &["port", "banner", "host_key_fp", "session_ok", "first_seen", "last_seen"],
            optional: &[],
        },
    ),
    (
        "smtp",
        Detail {
            required: &["port", "banner", "session_ok", "first_seen", "last_seen"],
            optional: &[],
        },
    ),
    (
        "dns_resolver",
        Detail {
            required: &[
                "port",
                "recursion_available",
                "rcode",
                "answer_correct",
                "first_seen",
                "last_seen",
            ],
            optional: &[],
        },
    ),
    (
        "bittorrent",
        Detail {
            required: &[
                "verified",
                "id_matches_ip",
                "first_seen",
                "last_seen",
                "last_reachable",
                "days_seen",
                "num_ports",
                "peak_num_ports",
                "indexer",
                "clients",
            ],
            optional: &[],
        },
    ),
];

/// What a row of `web`, a LIST with a row per port that answered, carries.
pub const WEB_KEYS: &[&str] = &[
    "port",
    "tls_ok",
    "session_ok",
    "status_code",
    "server",
    "location",
    "title",
    "cert_subject_cn",
    "cert_subject_o",
    "cert_issuer_dn",
    "cert_browser_trusted",
    "tls_version",
    "first_seen",
    "last_seen",
];

/// The keys of the objects every answer or a paid one carries beside the
/// details: each key a populated one serves must be one of these.
pub const OBJECTS: [(&str, &[&str]); 5] = [
    (
        "location",
        &[
            "continent",
            "continent_name",
            "country",
            "country_name",
            "timezone",
            "currency_code",
            "currency_name",
            "currency_symbol",
            "flag_emoji",
            "flag_unicode",
            "region",
            "region_code",
            "city",
            "postal_code",
            "latitude",
            "longitude",
            "accuracy_radius",
            "geoname_id",
            "dma_code",
            "last_changed",
        ],
    ),
    ("asn", &["asn", "name", "domain", "type", "prefix", "country", "rpki_status"]),
    ("company", &["name", "domain", "type", "country"]),
    (
        "abuse",
        &[
            "email",
            "name",
            "phone",
            "address",
            "country",
            "network",
            "validated",
            "unvalidated_since",
        ],
    ),
    ("user_agent", &["agent", "kind", "verdict"]),
];

const CLASS_KEYS: &[&str] = &["provider", "provider_name", "confidence", "last_seen"];
const PROXY_KEYS: &[&str] = &[
    "provider",
    "provider_name",
    "first_seen",
    "last_seen",
    "hits",
    "hits_days_pct",
    "providers_num",
];
const ISPPROXY_KEYS: &[&str] =
    &["provider", "provider_name", "first_seen", "last_seen", "confidence"];

pub struct Detail {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

pub fn assert_served_by_tier(answer: &Answer) {
    assert_eq!(answer.result.ip, PROBE, "{}: answered about the wrong address", answer.tier);
    assert!(!answer.result.is_bogon, "{}: a served answer is not a local one", answer.tier);
    assert_shape(answer);
}

/// Holds on every plan: presence is the plan, the value is the answer.
pub fn assert_shape(answer: &Answer) {
    let tier = answer.tier;
    assert!(answer.wire.get("ip").is_some_and(Value::is_string), "{tier}: ip is not a string");
    // `is_vpn` is on every answer but one whose `cap_reached` is true. The client
    // reads an absent one `None`.
    match answer.wire.get("is_vpn") {
        Some(served) => {
            let served = served
                .as_bool()
                .unwrap_or_else(|| panic!("{tier}: is_vpn must be a boolean: {served}"));
            assert_eq!(
                answer.result.is_vpn,
                Some(served),
                "{tier}: is_vpn disagrees with the wire"
            );
        }
        None => {
            assert!(answer.capped(), "{tier}: is_vpn is absent, and cap_reached is not true");
            assert_eq!(answer.result.is_vpn, None, "{tier}: an absent is_vpn reads absent");
        }
    }

    for (name, spec) in &MEMBERS {
        let flag = format!("is_{name}");
        if let Some(value) = answer.wire.get(&flag) {
            assert!(value.is_boolean(), "{tier}: {flag} is present, so it must be a real boolean");
        }
        let Some(object) = answer.wire.get(*name) else {
            continue;
        };
        // A detail object without its flag would leave a caller reading the
        // object to find out whether the address is flagged at all.
        assert!(answer.wire.contains_key(&flag), "{tier}: {name} is served without {flag}");
        assert_detail(tier, name, spec, object, answer.wire.get(&flag));
    }

    if let Some(rows) = answer.wire.get("web") {
        let rows = rows.as_array().unwrap_or_else(|| panic!("{tier}: web must be a list: {rows}"));
        let flag = answer.wire.get("is_web");
        assert!(flag.is_some(), "{tier}: web is served without is_web");
        assert_eq!(
            flag,
            Some(&Value::Bool(!rows.is_empty())),
            "{tier}: web's rows and is_web disagree"
        );
        for row in rows {
            let fields = row.as_object().unwrap_or_else(|| panic!("{tier}: a web row: {row}"));
            for key in fields.keys() {
                assert!(WEB_KEYS.contains(&key.as_str()), "{tier}: web.{key} is not documented");
            }
        }
    }
    // The AS's `type` is a paid plan's, so an answer carries it or does not: the
    // client reads a served one as served and a missing one `None`.
    if let Some(asn) = answer.wire.get("asn") {
        let served = asn.get("type").map(|kind| {
            kind.as_str().unwrap_or_else(|| panic!("{tier}: asn.type must be a string: {kind}"))
        });
        let held = answer.result.asn.as_deref().map(|asn| asn.r#type.as_deref());
        assert_eq!(held, Some(served), "{tier}: asn.type is read as the wire has it");
    }
    if let Some(hostname) = answer.wire.get("hostname") {
        assert!(hostname.is_string(), "{tier}: hostname must be a string: {hostname}");
    }
    for (name, keys) in &OBJECTS {
        let Some(object) = answer.wire.get(*name) else {
            continue;
        };
        let fields = object
            .as_object()
            .unwrap_or_else(|| panic!("{tier}: {name} must be an object: {object}"));
        for key in fields.keys() {
            assert!(keys.contains(&key.as_str()), "{tier}: {name}.{key} is not documented");
        }
    }
}

fn assert_detail(tier: &str, name: &str, spec: &Detail, object: &Value, flag: Option<&Value>) {
    let fields = object
        .as_object()
        .unwrap_or_else(|| panic!("{tier}: {name} must be an object when present, got {object}"));
    if fields.is_empty() {
        assert_eq!(
            flag,
            Some(&Value::Bool(false)),
            "{tier}: {name} is empty, so is_{name} is false"
        );
        return;
    }
    for key in spec.required {
        assert!(fields.contains_key(*key), "{tier}: {name} is populated but carries no {key}");
    }
    for key in fields.keys() {
        let documented =
            spec.required.contains(&key.as_str()) || spec.optional.contains(&key.as_str());
        assert!(documented, "{tier}: {name}.{key} is not a documented key of this detail object");
    }
}

/// The fields the CLIENT holds, by their wire names, so a test can say "this
/// field is absent" about the name the API serves rather than whatever the
/// generator called it. Every optional member skips serializing when it is
/// `None`, so what comes back is exactly what survived the decode.
pub fn client_fields(result: &Lookup) -> BTreeSet<String> {
    let value = serde_json::to_value(&result.answer).expect("re-encoding the answer");
    value.as_object().expect("the answer is an object").keys().cloned().collect()
}
