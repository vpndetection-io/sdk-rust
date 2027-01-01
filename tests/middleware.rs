// The middleware half of the shared conformance corpus, which every framework
// middleware in every language asserts, plus the Rust-specific parts of it.
//
// The framework-shaped half - extractors, a tower Layer - is asserted in the
// adapter crate against a real server. What is here is everything a framework
// cannot change.

mod support;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use support::{Route, Stub, corpus};
use vpndetection::middleware::{
    Bound, Condition, ConditionError, Core, IpSelector, OnMissingField, Options, RequestView,
    Value, from_json, header, xff,
};

const PUBLIC_IP: &str = "45.83.91.1";

/// The least a framework can offer, so the core is exercised without one.
struct Req {
    ip: Option<String>,
    headers: Vec<(String, String)>,
}

impl Req {
    fn from(ip: &str) -> Self {
        Self { ip: Some(ip.to_owned()), headers: Vec::new() }
    }

    fn nowhere() -> Self {
        Self { ip: None, headers: Vec::new() }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_ascii_lowercase(), value.to_owned()));
        self
    }

    fn view<T>(&self, body: impl FnOnce(&RequestView<'_>) -> T) -> T {
        let header = |name: &str| {
            let wanted = name.to_ascii_lowercase();
            self.headers.iter().find(|(k, _)| *k == wanted).map(|(_, v)| v.clone())
        };
        let framework_ip = || self.ip.clone();
        body(&RequestView { header: &header, framework_ip: &framework_ip })
    }

    // A view borrows this request, so the future has to be awaited while the
    // view is still alive - which a closure returning one cannot express.
    async fn evaluate(
        &self,
        core: &Core,
    ) -> Result<vpndetection::middleware::Lookup, ConditionError> {
        let header = |name: &str| {
            let wanted = name.to_ascii_lowercase();
            self.headers.iter().find(|(k, _)| *k == wanted).map(|(_, v)| v.clone())
        };
        let framework_ip = || self.ip.clone();
        core.evaluate(&RequestView { header: &header, framework_ip: &framework_ip }).await
    }
}

fn warnings() -> (Arc<Mutex<Vec<String>>>, vpndetection::middleware::Warn) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    (seen, Arc::new(move |m: &str| sink.lock().unwrap().push(m.to_owned())))
}

async fn serving(stub: &Stub, options: Options) -> Core {
    Core::new(options.client(stub.client().no_cache().retries(0).build().expect("build")))
        .expect("core")
}

fn answer(ip: &str, body: serde_json::Value) -> (String, Route) {
    let mut merged = json!({ "ip": ip });
    for (k, v) in body.as_object().expect("an object") {
        merged[k] = v.clone();
    }
    (format!("/{ip}"), Route::ok(merged.to_string()))
}

#[tokio::test]
async fn corpus_conditions() {
    for case in corpus::load().middleware.conditions {
        let ip = case.bogon.clone().unwrap_or_else(|| {
            case.body.as_ref().expect("a body")["ip"].as_str().expect("an ip").to_owned()
        });
        let routes = match (&case.bogon, &case.body) {
            // Answered locally, so this needs no route and pins the synthesized
            // shape rather than a fixture's idea of it.
            (Some(_), _) => vec![],
            (None, body) => {
                let mut served = body.clone().expect("a body");
                served.as_object_mut().expect("an object").remove("ip");
                vec![answer(&ip, served)]
            }
        };
        let stub = Stub::start(routes).await;
        let (seen, warn) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(from_json(&case.condition).expect("a readable condition"))
                .ip_selector({
                    let ip = ip.clone();
                    Arc::new(move |_: &RequestView<'_>| Some(ip.clone())) as IpSelector
                })
                .on_warn(warn),
        )
        .await;

        let found = Req::nowhere().evaluate(&core).await.expect("evaluate");

        assert_eq!(found.blocked, case.expect.blocked, "{}: {}", case.name, case.why);
        let reported: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.contains("does not include"))
            .cloned()
            .collect();
        assert_eq!(
            reported.len(),
            usize::from(!case.expect.missing.is_empty()),
            "{}: {}",
            case.name,
            case.why
        );
        for member in &case.expect.missing {
            assert!(reported[0].contains(member), "{}: {}", case.name, case.why);
        }
    }
}

#[test]
fn corpus_refuses_a_condition_that_constrains_nothing() {
    for case in corpus::load().middleware.invalid_conditions {
        let condition = from_json(&case.condition).expect("a readable condition");
        let Err(error) = Core::new(Options::new().block_condition(condition)) else {
            panic!("{}: accepted a condition that constrains nothing ({})", case.name, case.why);
        };
        assert!(error.to_string().contains("constrains nothing"), "{}", case.why);
    }
}

/// The refusal names the crate once: `Core::new` wrapped a message that already
/// did, so through 7.1.4 it read `vpndetection: vpndetection: block condition`.
#[test]
fn a_refused_condition_names_the_crate_once() {
    let Err(error) = Core::new(Options::new().block_condition(vec![Condition::new()])) else {
        panic!("an empty condition built");
    };
    let shown = error.to_string();
    assert!(shown.starts_with("vpndetection: block condition"), "{shown}");
    assert_eq!(shown.matches("vpndetection:").count(), 1, "{shown}");
}

/// A bound or a number that is NaN equals nothing, so a block condition holding one never
/// fires: it is refused when the middleware is built, wherever the term sits.
#[test]
fn a_block_condition_holding_a_nan_is_refused_when_it_is_built() {
    let hits = |bound: Bound| Condition::from([("resproxy", Condition::from([("hits", bound)]))]);
    let refused = [
        ("a NaN gte", hits(Bound::gte(f64::NAN))),
        ("a NaN lt", hits(Bound::lt(f64::NAN))),
        ("a NaN beside a number", hits(Bound::gte(5.0).and_lte(f64::NAN))),
        ("a NaN number term", Condition::from([("country", f64::NAN)])),
        ("an infinite number term", Condition::from([("country", f64::INFINITY)])),
        ("a NaN inside an any-of", Condition::from([("country", vec![1.0, f64::NAN])])),
        (
            "a NaN bound inside an any-of",
            Condition::from([("resproxy", vec![Bound::gte(1.0), Bound::gt(f64::NAN)])]),
        ),
    ];
    for (what, condition) in refused {
        let Err(error) = Core::new(Options::new().block_condition(vec![condition])) else {
            panic!("{what}: built");
        };
        assert!(error.to_string().contains("NaN"), "{what}: {error}");
    }
    // One in a list of conditions refuses the list.
    let listed = vec![Condition::from([("is_vpn", true)]), hits(Bound::gte(f64::NAN))];
    assert!(Core::new(Options::new().block_condition(listed)).is_err());

    // An infinite bound compares, and a finite policy builds.
    let built = Core::new(Options::new().block_condition(vec![
        hits(Bound::gt(f64::NEG_INFINITY).and_lt(f64::INFINITY)),
        Condition::from([("country", vec!["US", "CA"])]),
        Condition::from([("is_vpn", true)]),
    ]));
    assert!(built.is_ok(), "{:?}", built.err());
}

/// A populated object carries every member the plan includes, so a paid one it
/// lacks is a plan gap, named by its path under every `OnMissingField` that
/// reports. `vpn.confidence` comes with the top plan alone: through 7.1.4 a
/// condition on it below that plan blocked nobody and said nothing.
#[tokio::test]
async fn a_member_a_detail_object_leaves_out_is_a_plan_gap_named_by_its_path() {
    let stub = Stub::start([
        answer(
            PUBLIC_IP,
            json!({ "is_vpn": true, "vpn": { "provider": "nordvpn", "last_seen": "2026-09-01" } }),
        ),
        answer("66.249.66.1", json!({ "is_vpn": false, "vpn": {} })),
    ])
    .await;
    let vpn = |member: &str, want: &str| {
        Condition::from([("vpn", Condition::from([(member.to_owned(), want)]))])
    };
    let conditions = [
        ("vpn.confidence", vpn("confidence", "high")),
        ("vpn.method", vpn("method", "api")),
        ("vpn.confidence", vpn("confidence", "high").with("is_vpn", true)),
    ];
    for (path, condition) in &conditions {
        let core = |on: OnMissingField, warn| {
            Options::new()
                .block_condition(vec![condition.clone()])
                .on_missing_field(on)
                .on_warn(warn)
        };

        let (seen, warn) = warnings();
        let strict = serving(&stub, core(OnMissingField::Fail, warn)).await;
        let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(path);
        assert!(err.to_string().contains(path), "{err}");

        let (seen_warn, warn) = warnings();
        let lenient = serving(&stub, core(OnMissingField::Warn, warn)).await;
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
            assert!(!found.blocked, "{path}: a member the answer lacks matches nothing");
        }
        let seen_warn = seen_warn.lock().unwrap().clone();
        assert_eq!(seen_warn.len(), 1, "{path}: warned once: {seen_warn:?}");
        assert!(seen_warn[0].contains(&format!("names {path},")), "{}", seen_warn[0]);

        let (quiet, warn) = warnings();
        let ignoring = serving(&stub, core(OnMissingField::Ignore, warn)).await;
        assert!(!Req::from(PUBLIC_IP).evaluate(&ignoring).await.expect("evaluate").blocked);
        assert!(quiet.lock().unwrap().is_empty() && seen.lock().unwrap().is_empty());

        // An empty object is a false flag's, so nothing inside it is missing.
        let (quiet, warn) = warnings();
        let strict = serving(&stub, core(OnMissingField::Fail, warn)).await;
        let found = Req::from("66.249.66.1").evaluate(&strict).await.expect("an empty vpn");
        assert!(!found.blocked && quiet.lock().unwrap().is_empty(), "{path}");
    }

    // The same member served does match, so the term still blocks where it can.
    let served = serving(
        &stub,
        Options::new()
            .block_condition(vec![vpn("provider", "nordvpn")])
            .on_missing_field(OnMissingField::Fail),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&served).await.expect("evaluate").blocked);
}

/// A misspelled bound operator reads as a nested condition, `{"hits": {"gtee": 5}}`, which
/// never matches a number; the term is reported by its path through the missing-member report,
/// an error under `Fail` and one warning under `Warn`, and a bound spelled right still blocks.
#[tokio::test]
async fn a_misspelled_bound_operator_in_a_json_policy_is_reported_as_a_missing_member() {
    let stub = Stub::start([answer(
        PUBLIC_IP,
        json!({ "is_vpn": true, "is_resproxy": true, "resproxy": { "provider": "brightdata",
        "first_seen": "2026-06-01", "last_seen": "2026-09-01", "hits": 7, "hits_days_pct": 42,
        "providers_num": 2 } }),
    )])
    .await;
    let policy = |term: serde_json::Value| from_json(&json!({ "resproxy": { "hits": term } }));
    let cases = [
        (json!({ "gtee": 5 }), "resproxy.hits.gtee"),
        (json!({ "gte": 5, "ltt": 9 }), "resproxy.hits.ltt"),
        (json!({ "GTE": 5 }), "resproxy.hits.GTE"),
    ];
    for (term, path) in cases {
        let strict = serving(
            &stub,
            Options::new()
                .block_condition(policy(term.clone()).expect("a readable policy"))
                .on_missing_field(OnMissingField::Fail),
        )
        .await;
        let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(&term.to_string());
        assert!(err.to_string().contains(path), "{term}: {err}");

        let (seen, warn) = warnings();
        let lenient = serving(
            &stub,
            Options::new().block_condition(policy(term.clone()).expect("readable")).on_warn(warn),
        )
        .await;
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
            assert!(!found.blocked, "{term}: a misspelled operator matches nothing");
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1, "{term}: warned once: {seen:?}");
        assert!(seen[0].contains(path), "{term}: {}", seen[0]);
    }

    // A scalar member given an object is reported the same way.
    let strict = serving(
        &stub,
        Options::new()
            .block_condition(
                from_json(&json!({ "is_vpn": { "provider": "nordvpn" } })).expect("readable"),
            )
            .on_missing_field(OnMissingField::Fail),
    )
    .await;
    let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err("an object over a flag");
    assert!(err.to_string().contains("is_vpn.provider"), "{err}");

    // The bound spelled right blocks and reports nothing.
    let (seen, warn) = warnings();
    let right = serving(
        &stub,
        Options::new()
            .block_condition(policy(json!({ "gte": 5 })).expect("readable"))
            .on_missing_field(OnMissingField::Fail)
            .on_warn(warn),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&right).await.expect("evaluate").blocked);
    assert!(seen.lock().unwrap().is_empty());
}

/// A bound written by hand as a nested condition reads as a condition on a member
/// named `gte`, which no answer holds: through 7.1.4 it built, never blocked and
/// warned nothing.
#[tokio::test]
async fn a_bound_written_as_a_nested_condition_is_refused_when_it_is_built() {
    let asn = |written: Condition| Condition::from([("asn", Condition::from([("asn", written)]))]);
    let written = [
        Condition::from([("gte", 5)]),
        Condition::from([("gt", 5)]),
        Condition::from([("lte", 5)]),
        Condition::from([("lt", 5)]),
        Condition::from([("gte", 1), ("lt", 100)]),
    ];
    for bound in written {
        let Err(refused) = Core::new(Options::new().block_condition(vec![asn(bound.clone())]))
        else {
            panic!("{bound:?}: built");
        };
        let refused = refused.to_string();
        assert!(refused.contains("\"asn.asn\""), "{refused}");
        assert!(refused.contains("Bound::gte"), "{refused}");
    }

    // One alternative of an any-of, in a second condition of the list, is walked too.
    let port = vec![Value::from(80), Value::from(Condition::from([("gte", 8000)]))];
    let listed = vec![
        Condition::from([("is_vpn", true)]),
        Condition::from([("web", Condition::from([("port", port)]))]),
    ];
    let Err(refused) = Core::new(Options::new().block_condition(listed)) else {
        panic!("a bound inside an any-of: built");
    };
    assert!(refused.to_string().contains("\"web.port\""), "{refused}");

    // The Bound the message points at matches what the nested condition never did.
    let asn_served = json!({ "asn": { "asn": 9009, "name": "M247", "domain": "m247.com",
        "prefix": "146.70.116.0/24", "country": "RO", "rpki_status": "valid" } });
    let stub = Stub::start([answer(PUBLIC_IP, asn_served)]).await;
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "asn",
            Condition::from([("asn", Bound::gte(5.0))]),
        )])]),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked);
}

/// A number, a string or a flag holds no members, so a nested condition over one
/// can never match: its terms are reported by their paths, as a member the plan
/// does not serve is.
#[tokio::test]
async fn a_nested_condition_over_a_number_string_or_flag_is_reported_by_its_path() {
    let served = json!({ "is_tor": false, "asn": { "asn": 9009, "name": "M247",
        "domain": "m247.com", "prefix": "146.70.116.0/24", "country": "RO",
        "rpki_status": "valid" } });
    let stub = Stub::start([answer(PUBLIC_IP, served)]).await;
    let nested = [
        ("asn.asn.foo", json!({ "asn": { "asn": { "foo": 5 } } })),
        ("ip.foo", json!({ "ip": { "foo": "x" } })),
        ("is_tor.provider", json!({ "is_tor": { "provider": "nordvpn" } })),
    ];
    for (path, written) in nested {
        let condition = from_json(&written).expect("a readable condition");
        let (seen, warn) = warnings();
        let core =
            serving(&stub, Options::new().block_condition(condition.clone()).on_warn(warn)).await;
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
            assert!(!found.blocked, "{path}");
        }
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 1, "{path}: {seen:?}");
        assert!(seen[0].contains(&format!("names {path},")), "{path}: {}", seen[0]);

        let strict = serving(
            &stub,
            Options::new().block_condition(condition).on_missing_field(OnMissingField::Fail),
        )
        .await;
        assert!(Req::from(PUBLIC_IP).evaluate(&strict).await.is_err(), "{path}");
    }
}

/// A failed lookup lets the request through, so it is told: a refused key as an
/// error, a passing failure as a warning, once a minute, naming the kind and
/// holding no text of the answer or of the request. A bad request is told
/// nowhere. Through 7.1.4 only a spent quota was told.
#[tokio::test]
async fn corpus_failed_lookups_are_told_once_a_minute() {
    let case = corpus::load().middleware.failed_lookups;
    let condition = from_json(&case.condition).expect("a readable condition");
    for failed in &case.cases {
        for (fail_closed, outcome) in
            [(false, &case.expect.fail_open), (true, &case.expect.fail_closed)]
        {
            let mut route = Route::json(failed.status, failed.body.to_string());
            for (name, value) in &failed.headers {
                route = route.header(name, value);
            }
            let stub = Stub::start([(format!("/{PUBLIC_IP}"), route)]).await;
            let (errors, on_error) = warnings();
            let (warned, on_warn) = warnings();
            let options = Options::new()
                .block_condition(condition.clone())
                .fail_closed(fail_closed)
                .on_error(on_error)
                .on_warn(on_warn);
            let core = serving(&stub, options).await;

            for _ in 0..3 {
                let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
                assert_eq!(!found.blocked, outcome.passes, "{}: {}", failed.name, case.why);
                assert!(found.result.is_none(), "{}", failed.name);
            }

            let errors = errors.lock().unwrap().clone();
            let warned = warned.lock().unwrap().clone();
            let Some(log) = &failed.log else {
                assert!(errors.is_empty() && warned.is_empty(), "{}: {errors:?}", failed.name);
                continue;
            };
            assert_eq!(log.at_most_per_seconds, 60);
            let (told, other) =
                if log.level == "error" { (errors, warned) } else { (warned, errors) };
            assert_eq!((told.len(), other.len()), (1, 0), "{}: {told:?} {other:?}", failed.name);
            let line = &told[0];
            assert!(line.contains(&log.names), "{}: {line}", failed.name);
            let became = if fail_closed { "refused" } else { "let through" };
            assert!(line.contains(became), "{}: {line}", failed.name);
            let said = failed.body.as_object().expect("a body").values();
            for text in said.filter_map(|v| v.as_str()).chain([PUBLIC_IP]) {
                assert!(!line.contains(text), "{}: {line}", failed.name);
            }
        }
    }

    // Nothing listening is a network failure, told as a warning too.
    let (errors, on_error) = warnings();
    let (warned, on_warn) = warnings();
    let client = vpndetection::Client::builder()
        .base_url("http://127.0.0.1:9")
        .retries(0)
        .build()
        .expect("build");
    let core =
        Core::new(Options::new().client(client).on_error(on_error).on_warn(on_warn)).expect("core");
    for _ in 0..2 {
        Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    }
    let warned = warned.lock().unwrap();
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].contains("network") && !warned[0].contains("127.0.0.1"), "{warned:?}");
    assert!(errors.lock().unwrap().is_empty());
}

/// With no key, or a blank one, and no client of the caller's, the middleware
/// says so once when it is built, and still works. A caller's client is theirs
/// to judge.
#[tokio::test]
async fn corpus_a_middleware_built_with_no_key_warns_once() {
    let case = corpus::load().middleware.no_key;
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": true }))]).await;
    for key in &case.keys {
        let (seen, warn) = warnings();
        let mut options = Options::new().base_url(&stub.base_url).on_warn(warn);
        if let Some(key) = key {
            options = options.api_key(key.clone());
        }
        let core = Core::new(options).expect("core");
        for _ in 0..2 {
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
            assert!(found.result.is_some(), "{key:?}: {}", case.why);
        }
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), case.warnings, "{key:?}: {seen:?}");
        for named in [case.names.as_str(), "Options::api_key", "https://app.vpndetection.io"] {
            assert!(seen[0].contains(named), "{key:?}: {}", seen[0]);
        }
        assert!(seen[0].contains("block condition may never match"), "{}", seen[0]);
        assert!(!seen[0].chars().any(|c| c.is_ascii_digit()), "no figure: {}", seen[0]);
    }

    for options in [
        Options::new().client(stub.client().build().expect("build")),
        Options::new().base_url(&stub.base_url).api_key("key"),
    ] {
        let (seen, warn) = warnings();
        Core::new(options.on_warn(warn)).expect("core");
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock());
    }
}

#[tokio::test]
async fn enriches_without_blocking_when_no_condition_is_configured() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": true }))]).await;
    let core = serving(&stub, Options::new()).await;

    let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

    assert!(!found.blocked);
    assert_eq!(found.result.expect("a result").is_vpn, Some(true));
    assert_eq!(found.ip.as_deref(), Some(PUBLIC_IP));
}

#[tokio::test]
async fn a_condition_reaches_the_evidence_fields() {
    let stub = Stub::start([answer(
        PUBLIC_IP,
        json!({ "is_vpn": true, "vpn": { "provider": "MULLVAD" } }),
    )])
    .await;
    let other = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "vpn",
            Condition::from([("provider", "nordvpn")]),
        )])]),
    )
    .await;
    assert!(
        !Req::from(PUBLIC_IP).evaluate(&other).await.expect("evaluate").blocked,
        "a different provider must not match"
    );

    let cased = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([(
            "vpn",
            Condition::from([("provider", "mullvad")]),
        )])]),
    )
    .await;
    assert!(
        Req::from(PUBLIC_IP).evaluate(&cased).await.expect("evaluate").blocked,
        "a provider must compare without case"
    );
}

/// `is_bot` is a paid plan's, so on an answer that serves it a condition on it
/// blocks a bot's address and lets any other through, and the answer's `bot`
/// can be matched on whether its operator vouches for the address.
#[tokio::test]
async fn a_condition_on_is_bot_blocks_a_bots_address() {
    const BOT_IP: &str = "66.249.66.1";
    let stub = Stub::start([
        answer(
            BOT_IP,
            json!({ "is_vpn": false, "is_bot": true, "bot": { "provider": "google", "verified": true } }),
        ),
        answer(PUBLIC_IP, json!({ "is_vpn": false, "is_bot": false, "bot": {} })),
    ])
    .await;
    for condition in [
        Condition::from([("is_bot", true)]),
        Condition::from([("bot", Condition::from([("verified", true)]))]),
    ] {
        let core = serving(&stub, Options::new().block_condition(vec![condition])).await;
        assert!(
            Req::from(BOT_IP).evaluate(&core).await.expect("evaluate").blocked,
            "a bot's address must be blocked"
        );
        assert!(
            !Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked,
            "an address no bot uses must pass"
        );
    }
}

/// The network's type is a paid plan's, an `Option` that is `None` when it is
/// absent: the core reads the wire, so on a free plan's answer a condition on it
/// is a plan gap named by its path, on the first request and from the cache, and
/// a type the answer serves is judged as served.
#[tokio::test]
async fn a_condition_on_the_networks_type_reports_the_plan_gap_on_the_free_plan() {
    let with_type = |ip: &str, kind: &str| {
        answer(
            ip,
            json!({ "is_vpn": false, "asn": { "asn": 9009, "name": "M247 Europe SRL",
            "domain": "m247global.com", "type": kind, "prefix": "146.70.116.0/24",
            "country": "RO", "rpki_status": "valid" } }),
        )
    };
    let stub = Stub::start([
        answer(
            PUBLIC_IP,
            json!({ "is_vpn": false, "asn": { "asn": 9009, "name": "M247 Europe SRL",
            "domain": "m247global.com", "prefix": "146.70.116.0/24",
            "country": "RO", "rpki_status": "valid" } }),
        ),
        with_type("66.249.66.1", "hosting"),
        with_type("66.249.66.2", "isp"),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = |on: OnMissingField| {
        let client = stub.client().retries(0).build().expect("build");
        Core::new(
            Options::new()
                .client(client)
                .block_condition(vec![Condition::from([(
                    "asn",
                    Condition::from([("type", "hosting")]),
                )])])
                .on_missing_field(on)
                .on_warn(warn.clone()),
        )
        .expect("core")
    };

    let strict = core(OnMissingField::Fail);
    for round in ["first", "cached"] {
        let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(round);
        assert!(err.to_string().contains("asn.type"), "{round}: {err}");
    }
    assert_eq!(stub.count(), 1, "the second request was not a cache hit");

    let lenient = core(OnMissingField::Warn);
    for _ in 0..2 {
        let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
        assert!(!found.blocked, "a type the plan lacks never matches");
    }
    let reported = seen.lock().unwrap().clone();
    assert_eq!(reported.len(), 1, "warned once");
    assert!(reported[0].contains("asn.type"), "named by its path: {}", reported[0]);

    assert!(Req::from("66.249.66.1").evaluate(&strict).await.expect("evaluate").blocked);
    let other = Req::from("66.249.66.2").evaluate(&strict).await.expect("a served type");
    assert!(!other.blocked, "another served type is judged as served");
}

/// An answer that leaves `is_vpn` out reads `None`. The core reads the wire, so a
/// condition on it is a plan gap, on the first request and from the cache, never
/// a false: the request is not blocked, and an answer that does serve it is
/// judged as served.
#[tokio::test]
async fn a_condition_on_an_is_vpn_the_answer_lacks_reports_the_plan_gap() {
    let stub = Stub::start([
        answer(PUBLIC_IP, json!({ "is_relay": false, "is_tor": false })),
        answer("66.249.66.1", json!({ "is_vpn": true })),
        answer("66.249.66.2", json!({ "is_vpn": false })),
    ])
    .await;
    let (seen, warn) = warnings();
    let core = |on: OnMissingField| {
        let client = stub.client().retries(0).build().expect("build");
        Core::new(
            Options::new()
                .client(client)
                .block_condition(vec![Condition::from([("is_vpn", true)])])
                .on_missing_field(on)
                .on_warn(warn.clone()),
        )
        .expect("core")
    };

    let strict = core(OnMissingField::Fail);
    for round in ["first", "cached"] {
        let err = Req::from(PUBLIC_IP).evaluate(&strict).await.expect_err(round);
        assert!(err.to_string().contains("is_vpn"), "{round}: {err}");
    }
    assert_eq!(stub.count(), 1, "the second request was not a cache hit");

    let lenient = core(OnMissingField::Warn);
    for _ in 0..2 {
        let found = Req::from(PUBLIC_IP).evaluate(&lenient).await.expect("evaluate");
        assert!(!found.blocked, "a verdict the answer lacks never matches");
        assert_eq!(found.result.expect("a result").is_vpn, None, "the public type reads it absent");
    }
    let reported = seen.lock().unwrap().clone();
    assert_eq!(reported.len(), 1, "warned once");
    assert!(reported[0].contains("is_vpn"), "named: {}", reported[0]);

    assert!(Req::from("66.249.66.1").evaluate(&strict).await.expect("evaluate").blocked);
    let other = Req::from("66.249.66.2").evaluate(&strict).await.expect("a served verdict");
    assert!(!other.blocked, "a served false is judged as served");
}

#[tokio::test]
async fn a_bound_reaches_the_numeric_evidence() {
    let stub =
        Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": false, "resproxy": { "hits": 7 } }))])
            .await;
    for (bound, want) in [(Bound::gte(5.0), true), (Bound::gte(5.0).and_lt(7.0), false)] {
        let core = serving(
            &stub,
            Options::new().block_condition(vec![Condition::from([(
                "resproxy",
                Condition::from([("hits", bound)]),
            )])]),
        )
        .await;
        assert_eq!(
            Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked,
            want,
            "every bound given must hold"
        );
    }
}

#[tokio::test]
async fn fails_open_on_a_lookup_error_and_closed_only_when_asked() {
    let stub =
        Stub::start([(format!("/{PUBLIC_IP}"), Route::json(500, r#"{"error":"boom"}"#))]).await;

    let opened =
        serving(&stub, Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]))
            .await;
    let found = Req::from(PUBLIC_IP).evaluate(&opened).await.expect("evaluate");
    assert!(!found.blocked);
    assert!(found.error.is_some());
    assert!(found.result.is_none());

    let closed = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).fail_closed(true),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&closed).await.expect("evaluate").blocked);
}

/// A visitor can write any text into a header a selector trusts. `myip` there
/// was looked up as the server's own address.
#[tokio::test]
async fn text_that_is_no_address_fails_open_with_nothing_sent() {
    let case = corpus::load().not_addresses;
    let own = Route::ok(r#"{"ip":"45.83.91.1","is_vpn":true}"#);
    let stub = Stub::start([("/myip".to_owned(), own)]).await;
    let (seen, warn) = warnings();
    let options = |fail_closed| {
        Options::new()
            .block_condition(vec![Condition::from([("is_vpn", true)])])
            .ip_selector(header("X-Client-IP"))
            .allow_bots(true)
            .fail_closed(fail_closed)
            .on_warn(Arc::clone(&warn))
            .on_error(Arc::clone(&warn))
    };

    for fail_closed in [false, true] {
        let core = serving(&stub, options(fail_closed)).await;
        // A selector's answer is trimmed, and nothing at all has its own warning.
        for text in
            case.texts.iter().filter(|text| text.trim() == text.as_str() && !text.is_empty())
        {
            let request =
                Req::nowhere().with("X-Client-IP", text).with("User-Agent", "Googlebot/2.1");
            let found = request.evaluate(&core).await.expect("evaluate");
            assert_eq!(found.blocked, fail_closed, "{text:?}");
            assert!(found.result.is_none(), "{text:?}");
            assert_eq!(found.ip.as_deref(), Some(text.as_str()));
            let error = found.error.unwrap_or_else(|| panic!("{text:?}: no error"));
            assert_eq!(error.kind(), vpndetection::ErrorKind::BadRequest, "{text:?}: {error}");
        }
    }
    assert_eq!(stub.count(), 0, "{:?}", stub.calls());
    assert!(seen.lock().unwrap().is_empty(), "a visitor can cause it: {:?}", seen.lock().unwrap());
}

/// A request path cannot wait out a stalled lookup. The client the core builds
/// has to carry the middleware's timeout, not the SDK's 30 second default.
#[tokio::test]
async fn a_stalled_lookup_is_cut_off_at_the_middleware_timeout() {
    let stub = Stub::start_with_delay(
        [answer(PUBLIC_IP, json!({"is_vpn": false}))],
        Duration::from_secs(60),
    )
    .await;
    let core =
        Core::new(Options::new().base_url(&stub.base_url).timeout(Duration::from_millis(150)))
            .expect("core");

    let start = Instant::now();
    let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

    assert!(start.elapsed() < Duration::from_secs(5), "waited {:?}", start.elapsed());
    assert!(found.error.is_some(), "a lookup that timed out must say so");
    assert!(!found.blocked, "a timed out lookup fails open");
}

#[tokio::test]
async fn a_private_client_address_warns_once_and_never_reaches_the_network() {
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).on_warn(warn),
    )
    .await;

    for _ in 0..2 {
        let found = Req::from("10.0.0.7").evaluate(&core).await.expect("evaluate");
        assert!(!found.blocked, "local development must not lock you out of your own app");
        assert!(found.result.expect("a result").is_bogon);
    }

    assert_eq!(stub.count(), 0, "a bogon is answered locally");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "a misconfiguration is the same on every request");
    assert!(seen[0].contains("not a public address"));
    assert!(seen[0].contains("ip_selector") && seen[0].contains("xff(...)"), "{}", seen[0]);
    assert!(!seen[0].contains("trusted-proxy"), "a setting axum has none of: {}", seen[0]);
}

#[tokio::test]
async fn corpus_non_public_client_addresses_warn_once_however_many() {
    let case = corpus::load().middleware.bogon_warning;
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": false }))]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new()
            .block_condition(vec![Condition::from([("is_hosting", true)])])
            .ip_selector(header("X-Client-IP"))
            .on_warn(warn),
    )
    .await;

    for ip in &case.ips {
        let request = Req::nowhere().with("X-Client-IP", ip);
        let found = request.evaluate(&core).await.expect("evaluate");
        assert!(found.result.is_some_and(|result| result.is_bogon), "{ip}: {}", case.why);
    }
    assert_eq!(stub.count(), 0, "no lookup is sent: {}", case.why);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), case.warnings, "{}: {seen:?}", case.why);
        assert!(seen[0].contains(&case.ips[0]), "the first address is named: {}", seen[0]);
    }

    // A warning of another kind still comes out.
    Req::nowhere().with("X-Client-IP", PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), case.warnings + 1, "{seen:?}");
        assert!(seen[case.warnings].contains("is_hosting"), "{seen:?}");
    }

    // The zone of an address is any text the visitor wrote, so it is named without it.
    let (seen, warn) = warnings();
    let core =
        serving(&stub, Options::new().ip_selector(header("X-Client-IP")).on_warn(warn)).await;
    Req::nowhere().with("X-Client-IP", &case.zoned.ip).evaluate(&core).await.expect("evaluate");
    let zone = case.zoned.ip.split_once('%').expect("a zone").1;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].contains(&case.zoned.names), "{}", seen[0]);
    assert!(!seen[0].contains(zone), "{}: the zone reached the warning: {:?}", case.why, seen[0]);
}

// Any text may follow a zone's `%`, and a visitor can write the header it is in.
#[tokio::test]
async fn the_warning_of_a_zoned_address_leaves_its_zone_out() {
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core =
        serving(&stub, Options::new().ip_selector(header("X-Client-IP")).on_warn(warn)).await;
    let sent = "fe80::1%and whatever the visitor likes";

    let request = Req::nowhere().with("X-Client-IP", sent);
    let found = request.evaluate(&core).await.expect("evaluate");

    assert_eq!(found.ip.as_deref(), Some(sent), "the request keeps the text");
    let seen = seen.lock().unwrap();
    assert!(seen[0].contains("as fe80::1, which is not a public address"), "{}", seen[0]);
    assert!(!seen[0].contains("visitor"), "{}", seen[0]);
}

#[tokio::test]
async fn a_missing_member_warns_once_or_fails_on_request() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({ "is_vpn": true }))]).await;
    let (seen, warn) = warnings();
    let warned = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_hosting", true)])]).on_warn(warn),
    )
    .await;

    for _ in 0..2 {
        Req::from(PUBLIC_IP).evaluate(&warned).await.expect("evaluate");
    }
    let reported = seen.lock().unwrap().clone();
    assert_eq!(reported.len(), 1);
    assert!(reported[0].contains("is_hosting"));

    let strict = serving(
        &stub,
        Options::new()
            .block_condition(vec![Condition::from([("is_hosting", true)])])
            .on_missing_field(OnMissingField::Fail),
    )
    .await;
    assert!(Req::from(PUBLIC_IP).evaluate(&strict).await.is_err());
}

#[tokio::test]
async fn an_unresolvable_address_warns_and_does_not_block() {
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(
        &stub,
        Options::new().block_condition(vec![Condition::from([("is_vpn", true)])]).on_warn(warn),
    )
    .await;

    let found = Req::nowhere().evaluate(&core).await.expect("evaluate");

    assert!(!found.blocked);
    assert!(found.error.is_some());
    assert!(seen.lock().unwrap()[0].contains("could not resolve a client address"));
}

#[test]
fn selectors_read_what_they_say_they_read() {
    let chained =
        Req::from("10.0.0.1").with("X-Forwarded-For", "203.0.113.9, 70.41.3.18, 150.172.238.178");

    chained.view(|v| {
        assert_eq!(vpndetection::middleware::framework_ip()(v).as_deref(), Some("10.0.0.1"));
        assert_eq!(xff(0)(v).as_deref(), Some("203.0.113.9"));
        assert_eq!(xff(1)(v).as_deref(), Some("150.172.238.178"));
        assert_eq!(xff(2)(v).as_deref(), Some("70.41.3.18"));
        // Past the chain's length the depth is meaningless, so this falls back
        // to the left-most rather than indexing off the end.
        assert_eq!(xff(9)(v).as_deref(), Some("203.0.113.9"));
        assert_eq!(header("CF-Connecting-IP")(v).as_deref(), Some("10.0.0.1"));
    });

    Req::from("10.0.0.1").with("CF-Connecting-IP", "198.51.100.4").view(|v| {
        assert_eq!(header("CF-Connecting-IP")(v).as_deref(), Some("198.51.100.4"));
    });
    Req::from("10.0.0.1").view(|v| assert_eq!(xff(0)(v).as_deref(), Some("10.0.0.1")));
}

// Azure's gateways, among others, forward a visitor as `address:port`, and sent
// so the lookup failed as a bad request that let the visitor in.
#[tokio::test]
async fn corpus_an_address_with_its_port_is_looked_up_without_it() {
    let section = corpus::load().middleware.forwarded_port;
    let condition = from_json(&section.condition).expect("condition");
    let own: IpSelector = Arc::new(|view| (view.header)("x-client-ip"));

    for case in &section.cases {
        let (name, address, asked) = (&case.name, &case.address, &case.asked);
        let by_header = Req::nowhere().with("X-Client-IP", address);
        let forwarded = Req::nowhere().with("X-Forwarded-For", address);
        for (from, request, selector) in [
            ("the framework's accessor", Req::from(address), None),
            ("xff", forwarded, Some(xff(0))),
            ("header", Req::nowhere().with("X-Client-IP", address), Some(header("X-Client-IP"))),
            ("a selector of the app's own", by_header, Some(own.clone())),
        ] {
            let stub = Stub::start([answer(asked, json!({ "is_vpn": true }))]).await;
            let mut options = Options::new().block_condition(condition.clone());
            if let Some(selector) = selector {
                options = options.ip_selector(selector);
            }
            let core = serving(&stub, options).await;

            let found = request.evaluate(&core).await.expect("evaluate");

            assert_eq!(found.blocked, section.expect.blocked, "{name}, {from}: {}", section.why);
            assert_eq!(found.ip.as_deref(), Some(asked.as_str()), "{name}, {from}");
            assert_eq!(stub.count(), section.expect.requests, "{name}, {from}");
            assert_eq!(stub.calls(), [format!("/{asked}")], "{name}, {from}");
        }
    }
}

#[tokio::test]
async fn corpus_a_private_address_with_its_port_is_still_not_looked_up() {
    let section = corpus::load().middleware.forwarded_port;
    let private = section.private;
    let stub = Stub::start([]).await;
    let (seen, warn) = warnings();
    let core = serving(&stub, Options::new().on_warn(warn)).await;

    let found = Req::from(&private.address).evaluate(&core).await.expect("evaluate");

    assert_eq!(found.ip.as_deref(), Some(private.names.as_str()));
    assert!(found.result.is_some_and(|result| result.is_bogon), "{}", section.why);
    assert_eq!(stub.count(), private.requests);
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), private.warnings, "{seen:?}");
        let named = format!("as {}, which is not a public address", private.names);
        assert!(seen[0].contains(&named), "{seen:?}");
    }

    // Only a proxy writes a port, so a lookup of the app's own still refuses one.
    let client = stub.client().build().expect("build");
    for case in &section.cases {
        if case.address != case.asked {
            let err = client.lookup(&case.address).await.expect_err(&case.address);
            assert_eq!(err.kind(), vpndetection::ErrorKind::BadRequest, "{}: {err}", case.name);
        }
    }
    assert_eq!(stub.count(), private.requests);
}

// Anything else reaches the app, and the client, as the selector answered it.
#[tokio::test]
async fn only_a_port_or_brackets_are_read_off_an_address() {
    let stub = Stub::start([]).await;
    let core = serving(&stub, Options::new()).await;
    let long = format!("45.83.91.1:{}", "1".repeat(1 << 20));
    for address in [
        "45.83.91.1:",
        "45.83.91.1:123456",
        "45.83.91.1:https",
        "45.83.91.1:-1",
        "45.83.91.1:1:2",
        "example.com:443",
        "[45.83.91.1]:443",
        "[45.83.91.1]",
        "[2001:4860:4860::8888]443",
        "[2001:4860:4860::8888]:",
        "[2001:4860:4860::8888]:123456",
        "[2001:4860:4860::8888",
        "[]:443",
        long.as_str(),
    ] {
        let found = Req::from(address).evaluate(&core).await.expect("evaluate");

        assert_eq!(found.ip.as_deref(), Some(address));
        assert_eq!(
            found.error.map(|e| e.kind()),
            Some(vpndetection::ErrorKind::BadRequest),
            "{address:.60}"
        );
    }
    assert_eq!(stub.count(), 0);
}

// The agents an address may claim are counted under it, whatever port each
// connection came from.
#[tokio::test]
async fn a_crawlers_agent_goes_with_an_address_written_with_its_port() {
    let stub = Stub::start([answer(PUBLIC_IP, json!({}))]).await;
    let core = serving(&stub, Options::new().allow_bots(true)).await;

    let address = format!("{PUBLIC_IP}:51234");
    Req::from(&address)
        .with("User-Agent", "Googlebot/2.1")
        .evaluate(&core)
        .await
        .expect("evaluate");

    let calls = stub.requests();
    let target = calls[0].header("x-stub-target").expect("the lookup");
    assert!(target.starts_with(&format!("/{PUBLIC_IP}?user_agent=Googlebot")), "{target}");
}

#[test]
fn a_condition_read_from_json_is_the_one_written_in_rust() {
    let written = vec![
        Condition::new()
            .with("is_vpn", true)
            .with("vpn", Condition::from([("confidence", vec!["high", "medium"])])),
        Condition::from([("resproxy", Condition::from([("hits", Bound::gte(5.0).and_lt(100.0))]))]),
    ];
    let read = from_json(&json!([
        { "is_vpn": true, "vpn": { "confidence": ["high", "medium"] } },
        { "resproxy": { "hits": { "gte": 5, "lt": 100 } } },
    ]))
    .expect("a readable condition");

    assert_eq!(read, written);
}

#[test]
fn a_condition_that_is_not_an_object_is_refused_rather_than_ignored() {
    assert!(from_json(&json!("is_vpn")).is_err());
    assert!(from_json(&json!([{ "is_vpn": true }, 7])).is_err());
}

/// A capped lookup is a failed lookup: nothing is attached and no condition is
/// evaluated, so it fails open and `fail_closed` refuses it, and it is logged as
/// an error naming `quota_exceeded`, once however many requests are capped. A
/// request that is not capped logs nothing.
#[tokio::test]
async fn a_capped_lookup_is_a_failed_lookup() {
    let data = corpus::load();
    let case = data.middleware.capped;
    assert_eq!(case.expect.log.level, "error");
    assert_eq!(case.expect.log.at_most_per_seconds, 60);
    let ip = case.body["ip"].as_str().expect("an ip").to_owned();
    let condition = || from_json(&case.condition).expect("a readable condition");
    let capped_stub = || async {
        let mut served = case.body.clone();
        served.as_object_mut().expect("an object").remove("ip");
        Stub::start([answer(&ip, served)]).await
    };
    let logs = || {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let log: vpndetection::middleware::Warn =
            Arc::new(move |m: &str| sink.lock().unwrap().push(m.to_owned()));
        (seen, log)
    };

    for (fail_closed, outcome) in
        [(false, &case.expect.fail_open), (true, &case.expect.fail_closed)]
    {
        let stub = capped_stub().await;
        let (errors, on_error) = logs();
        let (warnings, on_warn) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(condition())
                .fail_closed(fail_closed)
                .on_error(on_error)
                .on_warn(on_warn),
        )
        .await;

        for round in 0..3 {
            let found = Req::from(&ip).evaluate(&core).await.expect("evaluate");

            assert_eq!(!found.blocked, outcome.passes, "fail_closed {fail_closed}, {round}");
            assert!(found.result.is_none(), "nothing is attached to a capped lookup");
            if let Some(attached) = outcome.attached {
                assert_eq!(attached, found.result.is_some(), "attached, as the corpus says");
            }
            let error = found.error.expect("the capped lookup is a failed one");
            assert_eq!(error.kind(), vpndetection::ErrorKind::QuotaExceeded);
            assert!(error.result().is_some(), "the error carries the answer");
        }
        assert_eq!(stub.count(), 3, "a capped answer is never retried");
        let errors = errors.lock().unwrap().clone();
        assert_eq!(errors.len(), 1, "once a minute, not once a request: {errors:?}");
        assert!(errors[0].contains(&case.expect.log.names), "naming quota_exceeded: {}", errors[0]);
        assert!(warnings.lock().unwrap().is_empty(), "no condition was evaluated: {warnings:?}");
    }

    // Not capped: logs nothing, and the answer is attached and judged.
    let stub = Stub::start([answer(&ip, json!({ "is_vpn": true, "cap_reached": false }))]).await;
    let (errors, on_error) = logs();
    let core = serving(&stub, Options::new().block_condition(condition()).on_error(on_error)).await;
    let found = Req::from(&ip).evaluate(&core).await.expect("evaluate");
    assert!(found.blocked, "an uncapped answer is judged");
    assert!(found.result.is_some(), "and attached");
    assert!(errors.lock().unwrap().is_empty(), "an uncapped request logs nothing");
}

/// A spent quota is a `429` with no `Retry-After` and no answer: the same failed
/// lookup as a capped one, so it fails open and `fail_closed` refuses it, and it
/// is logged as an error naming `quota_exceeded` once however many requests it
/// refuses, on the one limit a capped answer shares. A failure that is not a
/// spent quota writes no such line.
#[tokio::test]
async fn a_spent_quota_is_a_failed_lookup_logged_once_a_minute() {
    let data = corpus::load();
    let case = data.middleware.quota_spent;
    assert_eq!(case.status, 429);
    assert!(case.headers.is_empty(), "a spent quota carries no Retry-After");
    assert_eq!(case.expect.log.level, "error");
    assert_eq!(case.expect.log.at_most_per_seconds, 60);
    let condition = || from_json(&case.condition).expect("a readable condition");
    let spent = || {
        let mut route = Route::json(case.status, case.body.to_string());
        for (name, value) in &case.headers {
            route = route.header(name, value);
        }
        route
    };
    let logs = || {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let log: vpndetection::middleware::Warn =
            Arc::new(move |m: &str| sink.lock().unwrap().push(m.to_owned()));
        (seen, log)
    };

    for (fail_closed, outcome) in
        [(false, &case.expect.fail_open), (true, &case.expect.fail_closed)]
    {
        let stub = Stub::start([(format!("/{PUBLIC_IP}"), spent())]).await;
        let (errors, on_error) = logs();
        let (warnings, on_warn) = warnings();
        let core = serving(
            &stub,
            Options::new()
                .block_condition(condition())
                .fail_closed(fail_closed)
                .on_error(on_error)
                .on_warn(on_warn),
        )
        .await;

        for round in 0..3 {
            let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");

            assert_eq!(!found.blocked, outcome.passes, "fail_closed {fail_closed}, {round}");
            assert!(found.result.is_none(), "nothing is attached to a spent quota");
            if let Some(attached) = outcome.attached {
                assert_eq!(attached, found.result.is_some(), "attached, as the corpus says");
            }
            let error = found.error.expect("a spent quota is a failed lookup");
            assert_eq!(error.kind(), vpndetection::ErrorKind::QuotaExceeded);
            assert_eq!(error.status(), Some(429));
            assert!(error.result().is_none(), "a spent quota has no answer to carry");
            assert!(error.retry_after().is_none());
        }
        assert_eq!(stub.count(), 3, "a spent quota is never retried");
        let errors = errors.lock().unwrap().clone();
        assert_eq!(errors.len(), 1, "once a minute, not once a request: {errors:?}");
        assert!(errors[0].contains(&case.expect.log.names), "naming quota_exceeded: {}", errors[0]);
        assert!(
            errors[0].contains(case.body["error"].as_str().expect("the API's message")),
            "saying what the API said: {}",
            errors[0]
        );
        assert!(warnings.lock().unwrap().is_empty(), "no condition was evaluated: {warnings:?}");
    }

    // A capped answer and a spent quota are one limit: one line a minute between them.
    let capped = json!({ "is_vpn": true, "cap_reached": true });
    let stub =
        Stub::start([answer("45.83.91.2", capped), (format!("/{PUBLIC_IP}"), spent())]).await;
    let (errors, on_error) = logs();
    let core = serving(&stub, Options::new().block_condition(condition()).on_error(on_error)).await;
    for ip in ["45.83.91.2", PUBLIC_IP, "45.83.91.2", PUBLIC_IP] {
        Req::from(ip).evaluate(&core).await.expect("evaluate");
    }
    assert_eq!(errors.lock().unwrap().len(), 1, "the capped and the spent share a minute");

    // Not a spent quota: a rate limit (a 429 with Retry-After), an outage and an
    // unreadable answer each fail the lookup open, and none writes the line.
    for (what, route) in [
        ("a rate limit", Route::json(429, case.body.to_string()).header("Retry-After", "1")),
        ("a server error", Route::json(500, r#"{"error":"down"}"#)),
        ("an unavailable API", Route::json(503, r#"{"error":"down"}"#)),
        ("an unreadable answer", Route::ok("not json")),
    ] {
        let stub = Stub::start([(format!("/{PUBLIC_IP}"), route)]).await;
        let (errors, on_error) = logs();
        let core =
            serving(&stub, Options::new().block_condition(condition()).on_error(on_error)).await;
        let found = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        let error = found.error.unwrap_or_else(|| panic!("{what} failed the lookup"));
        assert_ne!(error.kind(), vpndetection::ErrorKind::QuotaExceeded, "{what}: {error}");
        assert!(!found.blocked, "{what} fails open");
        assert!(errors.lock().unwrap().is_empty(), "{what} writes no quota line");
    }
}

/// One web server, every member a row carries.
fn web_server(port: u16) -> serde_json::Value {
    json!({
        "web": [{
            "port": port, "tls_ok": true, "session_ok": true, "status_code": 200, "server": "nginx",
            "location": "", "title": "", "cert_subject_cn": "", "cert_subject_o": "",
            "cert_issuer_dn": "", "cert_browser_trusted": false, "tls_version": "TLSv1.3",
            "first_seen": "2026-12-01", "last_seen": "2026-12-20",
        }]
    })
}

/// An entry of a member's any-of list that names nothing is ignored. Through
/// 7.3.0 one that was an object naming nothing, a list holding one, or a bound
/// with no end set matched anything, so `{"web": [{"port": 443}, {"port": null}]}`
/// refused an address whose only web server was on port 80.
#[tokio::test]
async fn an_any_of_entry_that_names_nothing_is_ignored() {
    let other = "45.83.91.2";
    let stub =
        Stub::start([answer(PUBLIC_IP, web_server(80)), answer(other, web_server(443))]).await;
    let mut cases: Vec<(String, Vec<Condition>)> = [
        json!({ "web": [{ "port": 443 }, { "port": null }] }),
        json!({ "web": [{ "port": 443 }, { "port": false }] }),
        json!({ "web": [{ "port": 443 }, { "port": [] }] }),
        json!({ "web": [{ "port": 443 }, { "port": [null, false] }] }),
        json!({ "web": [{ "port": 443 }, {}] }),
        json!({ "web": [{ "port": 443 }, []] }),
        json!({ "web": [{ "port": 443 }, null] }),
        json!({ "web": [{ "port": 443 }, false] }),
        json!({ "web": [[{ "port": null }], { "port": 443 }] }),
        json!({ "web": [[{}, { "port": 443 }]] }),
        json!({ "web": { "port": [443, {}] } }),
        json!({ "web": { "port": [443, [{}]] } }),
    ]
    .into_iter()
    .map(|raw| (raw.to_string(), from_json(&raw).expect("a readable condition")))
    .collect();
    // JSON cannot write a bound with no end set, and code can.
    let ports = Value::AnyOf(vec![Value::from(443), Value::Bound(Bound::default())]);
    cases.push((
        "a bound with no end set".to_owned(),
        vec![Condition::from([("web", Condition::new().with("port", ports))])],
    ));

    let mut failed = Vec::new();
    for (name, condition) in cases {
        let core = serving(&stub, Options::new().block_condition(condition)).await;
        let on_80 = Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
        assert!(on_80.result.is_some(), "{name}: {:?}", on_80.error);
        let on_443 = Req::from(other).evaluate(&core).await.expect("evaluate");
        if on_80.blocked {
            failed.push(format!("{name}: refused an address serving only port 80"));
        }
        if !on_443.blocked {
            failed.push(format!("{name}: let an address serving port 443 through"));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// A `false` entry of a flag's any-of list is ignored too, so `[true, false]`
/// refuses on a true flag alone.
#[tokio::test]
async fn a_false_entry_of_a_flags_any_of_list_is_ignored() {
    let other = "45.83.91.2";
    let stub = Stub::start([
        answer(PUBLIC_IP, json!({ "is_vpn": false })),
        answer(other, json!({ "is_vpn": true })),
    ])
    .await;
    let condition = from_json(&json!({ "is_vpn": [true, false] })).expect("a readable condition");
    let core = serving(&stub, Options::new().block_condition(condition)).await;
    assert!(!Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate").blocked);
    assert!(Req::from(other).evaluate(&core).await.expect("evaluate").blocked);
}

/// A condition left with nothing once those entries are ignored is refused.
#[test]
fn a_condition_of_entries_that_name_nothing_is_refused_when_it_is_built() {
    let mut cases: Vec<Vec<Condition>> = [
        json!({ "web": [{ "port": null }] }),
        json!({ "web": [{}] }),
        json!({ "web": [] }),
        json!({ "web": [null, false] }),
        json!({ "web": [[{ "port": null }], {}] }),
        json!({ "web": { "port": [{}] } }),
        json!([{ "is_vpn": true }, { "web": [{ "port": null }] }]),
    ]
    .into_iter()
    .map(|raw| from_json(&raw).expect("a readable condition"))
    .collect();
    let empty = Value::AnyOf(vec![Value::Bound(Bound::default())]);
    cases.push(vec![Condition::new().with("web", Condition::new().with("port", empty))]);

    for condition in cases {
        let shown = format!("{condition:?}");
        let Err(err) = Core::new(Options::new().api_key("k").block_condition(condition)) else {
            panic!("{shown}: built");
        };
        assert!(err.to_string().contains("constrains nothing"), "{shown}: {err}");
    }
}

/// A base URL answering 404 is said on the error level, and a zone is free text a
/// visitor may write, sent with the address, so its 404 says nothing of the base
/// URL.
#[tokio::test]
async fn a_zoned_addresss_404_is_not_taken_for_a_wrong_base_url() {
    const ZONED: &str = "2606:4700:4700::1111%x/y";
    let missing = || Route::json(404, r#"{"error":"not found"}"#);
    let stub =
        Stub::start([(format!("/{ZONED}"), missing()), (format!("/{PUBLIC_IP}"), missing())]).await;
    let (errors, on_error) = warnings();
    let core = serving(&stub, Options::new().on_error(on_error)).await;

    let found = Req::from(ZONED).evaluate(&core).await.expect("evaluate");
    assert_eq!(found.error.expect("failed").status(), Some(404));
    assert!(errors.lock().unwrap().is_empty(), "{:?}", errors.lock().unwrap());

    Req::from(PUBLIC_IP).evaluate(&core).await.expect("evaluate");
    let errors = errors.lock().unwrap();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("bad_request (HTTP 404)"), "{}", errors[0]);
    assert!(!errors[0].contains(PUBLIC_IP) && !errors[0].contains(&stub.base_url), "{}", errors[0]);
}

#[test]
fn an_empty_block_condition_list_is_refused_but_an_unset_option_is_valid() {
    Core::new(Options::new().api_key("key")).expect("no block condition");
    let empty = from_json(&json!([])).expect("an empty list");
    let Err(error) = Core::new(Options::new().api_key("key").block_condition(empty)) else {
        panic!("accepted an empty block condition list");
    };
    assert!(error.to_string().contains("constrains nothing"), "{error}");
}
