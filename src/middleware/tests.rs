// What an integration test cannot reach: how long, and how many, addresses
// remember their crawler agents. Waiting out the hour is not a test.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::{AGENTS_ADDRESSES, AGENTS_TTL, Agents, CAPPED_LOG_EVERY, Core, Options};

#[test]
fn an_address_is_remembered_for_an_hour_from_its_first_agent() {
    assert_eq!(AGENTS_TTL, Duration::from_secs(60 * 60));
    assert_eq!(AGENTS_ADDRESSES, 10_000);
    let policy = Agents::new().seen.policy();
    assert_eq!(policy.time_to_live(), Some(AGENTS_TTL), "counted from the entry's write");
    assert_eq!(policy.time_to_idle(), None, "a read would extend the hour");
    assert_eq!(policy.max_capacity(), Some(AGENTS_ADDRESSES));
}

/// A capped lookup is logged at most once a minute per middleware, clones
/// included, and again once the minute is past.
#[test]
fn a_capped_lookup_is_logged_once_a_minute() {
    assert_eq!(CAPPED_LOG_EVERY, Duration::from_secs(60));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&seen);
    let core = Core::new(Options::new().on_error(Arc::new(move |message: &str| {
        sink.lock().unwrap().push(message.to_owned());
    })))
    .expect("core");
    let clone = core.clone();
    let start = Instant::now();
    let minute = Duration::from_secs(60);

    core.log_capped(start);
    clone.log_capped(start + Duration::from_secs(1));
    core.log_capped(start + minute - Duration::from_millis(1));
    assert_eq!(seen.lock().unwrap().len(), 1, "within the minute, one line");

    clone.log_capped(start + minute);
    core.log_capped(start + minute + Duration::from_secs(30));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "a minute on, one more");
    assert!(seen.iter().all(|line| line.contains("quota_exceeded")), "{seen:?}");
}
