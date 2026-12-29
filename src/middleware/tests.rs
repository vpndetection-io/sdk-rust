// What an integration test cannot reach: how long, and how many, addresses
// remember their crawler agents. Waiting out the hour is not a test.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{AGENTS_ADDRESSES, AGENTS_TTL, Agents, Core, LOG_EVERY, Options, RequestView};
use crate::{Error, ErrorKind};

#[test]
fn an_address_is_remembered_for_an_hour_from_its_first_agent() {
    assert_eq!(AGENTS_TTL, Duration::from_secs(60 * 60));
    assert_eq!(AGENTS_ADDRESSES, 10_000);
    let policy = Agents::new().seen.policy();
    assert_eq!(policy.time_to_live(), Some(AGENTS_TTL), "counted from the entry's write");
    assert_eq!(policy.time_to_idle(), None, "a read would extend the hour");
    assert_eq!(policy.max_capacity(), Some(AGENTS_ADDRESSES));
}

/// A bogon is answered here and its agent never sent, so it takes no room among
/// the addresses whose agents are remembered, which a visitor writing a private
/// address a request into a trusted header would otherwise fill.
#[tokio::test]
async fn an_address_that_is_not_public_takes_no_room_for_its_agent() {
    let options = Options::new().allow_bots(true).on_warn(Arc::new(|_: &str| {}));
    let core = Core::new(options).expect("core");
    let header = |name: &str| (name == "user-agent").then(|| "Googlebot/2.1".to_owned());

    for ip in ["10.0.0.1", "fe80::1%eth0"] {
        let framework_ip = || Some(ip.to_owned());
        let view = RequestView { header: &header, framework_ip: &framework_ip };
        let found = core.evaluate(&view).await.expect("evaluate");
        assert!(found.result.is_some_and(|result| result.is_bogon), "{ip}");
    }

    let seen = &core.agents.as_ref().expect("allow_bots").seen;
    seen.run_pending_tasks().await;
    assert_eq!(seen.entry_count(), 0);
}

/// A visitor can write any text into a header a selector trusts, so only a public
/// address takes room among those remembered: 8 KB of other text is not kept.
#[tokio::test]
async fn text_that_is_no_public_address_is_not_remembered() {
    let options = Options::new()
        .allow_bots(true)
        .base_url("http://127.0.0.1:9")
        .on_warn(Arc::new(|_: &str| {}));
    let core = Core::new(options).expect("core");
    let header = |name: &str| (name == "user-agent").then(|| "Googlebot/2.1".to_owned());
    let long = "z".repeat(8192);

    for ip in [
        format!("9.9.9.9 {long}"),
        format!("2606:4700:4700::1111%{long}"),
        "::ffff:9.9.9.9%eth0".to_owned(),
        "9.9.9.9:https".to_owned(),
        "[9.9.9.9]".to_owned(),
        "example.com".to_owned(),
    ] {
        let framework_ip = || Some(ip.clone());
        let view = RequestView { header: &header, framework_ip: &framework_ip };
        let found = core.evaluate(&view).await.expect("evaluate");
        assert!(found.error.is_some(), "{ip:.40}: looked up, and failed");
    }

    let seen = &core.agents.as_ref().expect("allow_bots").seen;
    seen.run_pending_tasks().await;
    assert_eq!(seen.entry_count(), 0);
}

/// A proxy writes a new port for each connection, so what an address is
/// remembered under holds none, or each would earn four more agents.
#[tokio::test]
async fn an_address_written_with_its_port_is_remembered_without_it() {
    let options = Options::new()
        .allow_bots(true)
        .base_url("http://127.0.0.1:9")
        .on_warn(Arc::new(|_: &str| {}));
    let core = Core::new(options).expect("core");
    let header = |name: &str| (name == "user-agent").then(|| "Googlebot/2.1".to_owned());

    for ip in ["9.9.9.9:443", "9.9.9.9:51234", "9.9.9.9", "[2606:4700:4700::1111]:443"] {
        let framework_ip = || Some(ip.to_owned());
        let view = RequestView { header: &header, framework_ip: &framework_ip };
        core.evaluate(&view).await.expect("evaluate");
    }

    let seen = &core.agents.as_ref().expect("allow_bots").seen;
    seen.run_pending_tasks().await;
    assert_eq!(seen.entry_count(), 2);
    assert!(seen.contains_key("9.9.9.9"));
    assert!(seen.contains_key("2606:4700:4700::1111"));
}

/// A lookup that raised `quota_exceeded` is logged at most once a minute per
/// middleware, clones included, a capped answer and a spent quota sharing the one
/// limit, and again once the minute is past.
#[test]
fn a_quota_exceeded_is_logged_once_a_minute() {
    assert_eq!(LOG_EVERY, Duration::from_secs(60));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&seen);
    let core = Core::new(Options::new().on_error(Arc::new(move |message: &str| {
        sink.lock().unwrap().push(message.to_owned());
    })))
    .expect("core");
    let clone = core.clone();
    let spent = Error::Api {
        kind: ErrorKind::QuotaExceeded,
        message: "the quota is used".to_owned(),
        status: 429,
        retry_after: None,
    };
    let capped = Error::Capped { result: Box::new(crate::bogon::bogon_lookup("10.0.0.1")) };
    let start = Instant::now();
    let minute = Duration::from_secs(60);

    core.log_quota_exceeded(start, &capped);
    clone.log_quota_exceeded(start + Duration::from_secs(1), &spent);
    core.log_quota_exceeded(start + minute - Duration::from_millis(1), &capped);
    assert_eq!(seen.lock().unwrap().len(), 1, "within the minute, one line");

    clone.log_quota_exceeded(start + minute, &spent);
    core.log_quota_exceeded(start + minute + Duration::from_secs(30), &capped);
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "a minute on, one more");
    assert!(seen.iter().all(|line| line.contains("quota_exceeded")), "{seen:?}");
    assert!(
        seen[1].contains("(HTTP 429): the quota is used"),
        "a spent quota says what the API did: {seen:?}"
    );
}

/// A refused key, a passing failure and a spent quota are each told once a
/// minute on a clock of their own, so one never silences another, and a bad
/// request with no 404, which a visitor can cause, is told nowhere.
#[test]
fn each_kind_of_failed_lookup_has_a_minute_of_its_own() {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = |tag: &'static str| {
        let lines = Arc::clone(&lines);
        Arc::new(move |message: &str| lines.lock().unwrap().push(format!("{tag} {message}")))
    };
    let core = Core::new(Options::new().api_key("key").on_error(sink("E")).on_warn(sink("W")))
        .expect("core");
    let failed =
        |kind| Error::Api { kind, message: "said".to_owned(), status: 0, retry_after: None };
    let start = Instant::now();

    for offset in [0, 30, 59, 60] {
        let now = start + Duration::from_secs(offset);
        for kind in [
            ErrorKind::Unauthorized,
            ErrorKind::Forbidden,
            ErrorKind::Network,
            ErrorKind::ServerError,
            ErrorKind::RateLimited,
            ErrorKind::BadRequest,
            ErrorKind::QuotaExceeded,
        ] {
            core.log_failed_lookup(now, "1.1.1.1", &failed(kind));
        }
    }

    let lines = lines.lock().unwrap();
    let told: Vec<&str> = lines.iter().map(|line| &line[..line.find(". While").unwrap()]).collect();
    let each = [
        "E a lookup failed as unauthorized, so check the API key",
        "W a lookup failed as network",
        "E a lookup raised quota_exceeded",
    ];
    assert_eq!(told, [each, each].concat(), "{lines:?}");
}
