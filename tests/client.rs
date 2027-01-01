// The Rust-specific API surface, as distinct from the shared conformance corpus
// in conformance.rs.

mod support;

use std::time::{Duration, Instant};

use serde_json::json;
use support::{Route, Stub};
use vpndetection::{
    BatchOptions, Client, DatabaseFormat, DownloadOutcome, Error, ErrorKind, LicenseType,
    LookupOptions, Standing,
};

/// An origin that holds every request this long before answering, so only a
/// timeout ends the wait, and how long a call took says WHICH timeout fired.
const STALL: Duration = Duration::from_secs(60);
/// Far above the per-call value, so a per-call timeout that was accepted and
/// ignored shows up as a call that ran long.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
const CALL_TIMEOUT: Duration = Duration::from_millis(150);
/// Short enough to wait for, long above `CALL_TIMEOUT`, and far below the
/// client's 30 second read timeout, so only the whole-attempt deadline fits.
const BODY_CLIENT_TIMEOUT: Duration = Duration::from_secs(1);

/// Enough addresses for seven chunks of the batch endpoint's 1000, so a
/// concurrency bound has something to bound: one request per chunk, and only
/// the chunks overlap.
fn many_addrs() -> Vec<String> {
    (0..6001).map(|i| format!("9.{}.{}.{}", 1 + i / 65536, (i / 256) % 256, i % 256)).collect()
}

fn many_routes() -> Vec<(String, Route)> {
    let addrs = many_addrs();
    Stub::ok_routes(&addrs.iter().map(String::as_str).collect::<Vec<_>>())
}

/// Peak in-flight is the only measurement that tells a real limit from an option
/// that was accepted and ignored.
#[tokio::test]
async fn batch_concurrency_is_configurable_per_call() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new().concurrency(3)).await;

    assert_eq!(stub.count(), 7, "one request per chunk of 1000");
    assert!(
        stub.peak_in_flight() <= 3,
        "peak in flight was {}, want at most 3",
        stub.peak_in_flight()
    );
    assert!(stub.peak_in_flight() > 1, "requests never overlapped");
}

#[tokio::test]
async fn a_per_call_concurrency_overrides_the_client_default() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().concurrency(2).build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new().concurrency(6)).await;

    let peak = stub.peak_in_flight();
    assert!(peak > 2, "override ignored: peak in flight was {peak}, want above 2");
    assert!(peak <= 6, "peak in flight was {peak}, want at most 6");
}

#[tokio::test]
async fn without_an_override_the_client_concurrency_still_applies() {
    let stub = Stub::start_with_delay(many_routes(), Duration::from_millis(20)).await;
    let client = stub.client().no_cache().concurrency(2).build().expect("build");

    client.lookup_batch(many_addrs(), BatchOptions::new()).await;

    assert!(stub.peak_in_flight() <= 2, "peak in flight was {}", stub.peak_in_flight());
}

/// Zero would leave nothing to run the chunks, so the whole batch is refused as a
/// bad request, every address answered with that refusal, before any request.
#[tokio::test]
async fn a_per_call_concurrency_below_one_is_refused_before_any_request() {
    let stub = Stub::start(Stub::ok_routes(&["1.1.1.1", "9.9.9.9"])).await;
    let client = stub.client().no_cache().build().expect("build");

    // Bounded: a limit of zero handed to the stream never polls a chunk at all,
    // so without the refusal this call would wait forever.
    let got = tokio::time::timeout(
        Duration::from_secs(10),
        client.lookup_batch(["1.1.1.1", "10.0.0.1", "9.9.9.9"], BatchOptions::new().concurrency(0)),
    )
    .await
    .expect("a batch at concurrency 0 never settled");

    assert_eq!(stub.count(), 0, "a refused batch still sent a request");
    assert_eq!(got.keys().collect::<Vec<_>>(), ["1.1.1.1", "10.0.0.1", "9.9.9.9"]);
    for (ip, answer) in &got {
        let err = answer.as_ref().expect_err("a refused batch answered an address");
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{ip}: {err}");
        assert!(!err.retryable(), "{ip}: retrying cannot fix the option");
    }
}

/// Chunking is the SDK's job, so a batch has no size limit of its own: 2,500
/// addresses are three requests of at most 1000, never a refusal and never a
/// request per address.
#[tokio::test]
async fn a_batch_of_any_size_is_chunked_rather_than_refused() {
    let addrs: Vec<String> = many_addrs().into_iter().take(2500).collect();
    let stub =
        Stub::start(Stub::ok_routes(&addrs.iter().map(String::as_str).collect::<Vec<_>>())).await;
    let client = stub.client().no_cache().build().expect("build");

    let got = client.lookup_batch(&addrs, BatchOptions::new()).await;

    let requests = stub.requests();
    assert_eq!(requests.len(), 3, "2500 addresses are three chunks of up to 1000");
    for call in &requests {
        assert_eq!(call.path, "/batch");
        let body: serde_json::Value = serde_json::from_str(&call.body).expect("a JSON body");
        let sent = body["ips"].as_array().expect("an ips array").len();
        assert!(sent <= 1000, "a chunk carried {sent} addresses");
    }
    assert_eq!(got.len(), 2500);
    for ip in &addrs {
        let answer = got[ip].as_ref().unwrap_or_else(|e| panic!("{ip}: {e}"));
        assert_eq!(&answer.ip, ip, "{ip} should be answered for itself");
    }
}

/// The longest body `POST /batch` reads; one byte more is refused whole.
const BODY_LIMIT: usize = 3_145_728;

/// A chunk is cut by its bytes as well as its count, so over-long lines never
/// fail the good addresses sent with them.
#[tokio::test]
async fn long_lines_in_a_batch_never_fail_the_addresses_sent_with_them() {
    let good: Vec<String> =
        (0..600).map(|i| format!("45.83.{}.{}", i / 200, i % 200 + 1)).collect();
    let junk = (0..400).map(|i| format!("{i:03}{}", "x".repeat(8_997)));
    let refs: Vec<&str> = good.iter().map(String::as_str).collect();
    let stub = Stub::start(Stub::ok_routes(&refs)).await;
    stub.limit_batch_body(BODY_LIMIT);
    let client = stub.client().retries(0).build().expect("build");
    let input: Vec<String> = good.iter().cloned().chain(junk).collect();

    let got = client.lookup_batch(&input, BatchOptions::new()).await;

    assert_eq!(got.keys().cloned().collect::<Vec<_>>(), input, "the order as asked");
    let failed = good.iter().filter(|ip| got[ip.as_str()].is_err()).count();
    assert_eq!(failed, 0, "good addresses failed");
    let longest = stub.requests().iter().map(|call| call.body.len()).max().expect("a call");
    assert!(longest <= BODY_LIMIT, "a body of {longest} bytes");
}

/// An entry too long to fit alone is sent alone, and the 413 is its own error.
#[tokio::test]
async fn an_entry_too_long_for_any_request_fails_alone() {
    let stub = Stub::start(Stub::ok_routes(&["45.83.91.1", "45.83.91.2"])).await;
    stub.limit_batch_body(BODY_LIMIT);
    let client = stub.client().retries(2).build().expect("build");
    let long = "x".repeat(BODY_LIMIT + 1);

    let got =
        client.lookup_batch(["45.83.91.1", long.as_str(), "45.83.91.2"], BatchOptions::new()).await;

    assert!(got["45.83.91.1"].is_ok() && got["45.83.91.2"].is_ok());
    let err = got[long.as_str()].as_ref().expect_err("too long for any request");
    assert_eq!((err.status(), err.kind()), (Some(413), ErrorKind::BadRequest), "{err}");
    assert_eq!(stub.count(), 2, "one request for the long line and one for the rest");
}

/// An agent counts against the body as it is written: a control character is
/// six bytes of JSON.
#[tokio::test]
async fn a_batch_counts_its_agents_as_json_writes_them() {
    let good: Vec<String> = (1..=200).map(|i| format!("45.83.91.{i}")).collect();
    let refs: Vec<&str> = good.iter().map(String::as_str).collect();
    let stub = Stub::start(Stub::ok_routes(&refs)).await;
    stub.limit_batch_body(BODY_LIMIT);
    let client = stub.client().retries(0).build().expect("build");
    let agents = good.iter().map(|ip| (ip.clone(), "\u{1}".repeat(3_000)));

    let got = client.lookup_batch(&good, BatchOptions::new().user_agents(agents)).await;

    assert_eq!(got.values().filter(|answer| answer.is_err()).count(), 0);
    let longest = stub.requests().iter().map(|call| call.body.len()).max().expect("a call");
    assert!(longest <= BODY_LIMIT, "a body of {longest} bytes");
}

#[tokio::test]
async fn retries_are_configurable_per_call() {
    let stub =
        Stub::start([("/9.9.9.9".to_owned(), Route::json(500, r#"{"error":"lookup failed"}"#))])
            .await;
    let client = stub.client().no_cache().retries(0).build().expect("build");

    client
        .lookup_with("9.9.9.9", LookupOptions::new().retries(2))
        .await
        .expect_err("a 500 should have failed the lookup");

    // One initial attempt plus two retries, rather than the client's zero.
    assert_eq!(stub.count(), 3);
}

/// Every call that takes `LookupOptions` is held to it, because each one reads
/// the option separately and a call that forgot would still compile.
#[tokio::test]
async fn a_per_call_timeout_below_the_clients_is_the_one_that_fires() {
    let stub = Stub::start_with_delay(Stub::ok_routes(&["9.9.9.9"]), STALL).await;
    let client =
        stub.client().no_cache().retries(0).timeout(CLIENT_TIMEOUT).build().expect("build");
    let opts = || LookupOptions::new().timeout(CALL_TIMEOUT);

    for (call, (err, took)) in [
        ("lookup_with", stalled(client.lookup_with("9.9.9.9", opts())).await),
        ("my_ip_with", stalled(client.my_ip_with(opts())).await),
        ("my_entitlement_with", stalled(client.my_entitlement_with(opts())).await),
    ] {
        assert!(
            took < CLIENT_TIMEOUT / 2,
            "{call} waited {took:?}: the call's timeout was ignored"
        );
        assert_timed_out(call, &err);
    }
}

/// Per attempt at each chunk. A chunk that runs out of time marks every address
/// in it, the same as any other chunk that fails as a whole.
#[tokio::test]
async fn a_per_call_timeout_bounds_each_chunk_of_a_batch() {
    let stub = Stub::start_with_delay(Stub::ok_routes(&["1.1.1.1", "9.9.9.9"]), STALL).await;
    let client =
        stub.client().no_cache().retries(0).timeout(CLIENT_TIMEOUT).build().expect("build");

    let start = Instant::now();
    let got = client
        .lookup_batch(["1.1.1.1", "9.9.9.9"], BatchOptions::new().timeout(CALL_TIMEOUT))
        .await;

    let took = start.elapsed();
    assert!(took < CLIENT_TIMEOUT / 2, "the batch waited {took:?}: its timeout was ignored");
    assert_eq!(got.len(), 2);
    for (ip, answer) in &got {
        assert_timed_out(ip, answer.as_ref().expect_err("a stalled chunk cannot have answered"));
    }
}

/// A deadline that stopped at the response head would never end a body stalled
/// after it, nor one trickled a byte at a time so that no single read stalls.
/// The call's own value fires first, then a call without one is held to the
/// client's.
#[tokio::test]
async fn the_timeout_covers_a_body_that_stalls_or_trickles() {
    let answer = format!(r#"{{"ip":"9.9.9.9","is_vpn":false,"pad":"{}"}}"#, "x".repeat(400));
    for (shape, route) in [
        ("stalled", Route::ok(answer.clone()).stalling_after(8)),
        ("trickled", Route::ok(answer.clone()).trickling(Duration::from_millis(20))),
    ] {
        let stub = Stub::start([("/9.9.9.9".to_owned(), route)]).await;
        let client = stub
            .client()
            .no_cache()
            .retries(0)
            .timeout(BODY_CLIENT_TIMEOUT)
            .build()
            .expect("build");

        let opts = LookupOptions::new().timeout(CALL_TIMEOUT);
        let (err, took) = stalled(client.lookup_with("9.9.9.9", opts)).await;
        assert_timed_out(shape, &err);
        assert!(
            took >= CALL_TIMEOUT && took < BODY_CLIENT_TIMEOUT,
            "{shape}: the call's timeout fired after {took:?}"
        );

        let (err, took) = stalled(client.lookup("9.9.9.9")).await;
        assert_timed_out(shape, &err);
        assert!(
            took >= BODY_CLIENT_TIMEOUT && took < BODY_CLIENT_TIMEOUT * 3,
            "{shape}: the client's timeout fired after {took:?}"
        );
    }
}

/// The database calls take no per-call options, so the client's timeout is the
/// one that has to reach them. Asking for a download link is one of them; the
/// transfer that follows is not (`tests/download.rs`).
#[tokio::test]
async fn the_client_timeout_bounds_the_database_calls() {
    let stub = Stub::start_with_delay(
        [
            ("/api/v1/database/list".to_owned(), Route::ok(r#"{"databases":[]}"#)),
            ("/api/v1/database/download".to_owned(), Route::json(302, "")),
        ],
        STALL,
    )
    .await;
    let client =
        stub.client().api_key("key").retries(0).timeout(CALL_TIMEOUT).build().expect("build");
    let database = client.database();

    for (call, (err, took)) in [
        ("list", stalled(database.list()).await),
        ("download_url", stalled(database.download_url("cdn_ip_v1", DatabaseFormat::Csvgz)).await),
    ] {
        assert!(
            took < CLIENT_TIMEOUT / 2,
            "{call} waited {took:?}: the client timeout never fired"
        );
        assert_timed_out(call, &err);
    }
}

/// A 429 with no Retry-After is a spent quota, and retrying it is hammering a
/// quota that will not recover until it resets.
#[tokio::test]
async fn a_spent_quota_is_never_retried() {
    let stub = Stub::start([(
        "/9.9.9.9".to_owned(),
        Route::json(429, r#"{"error":"request quota exceeded"}"#),
    )])
    .await;
    let client = stub.client().no_cache().retries(5).build().expect("build");

    let err = client.lookup("9.9.9.9").await.expect_err("a 429 should fail");

    assert_eq!(err.kind(), ErrorKind::QuotaExceeded);
    assert_eq!(stub.count(), 1);
}

#[tokio::test]
async fn a_rate_limit_is_retried_after_the_server_supplied_wait() {
    let stub = Stub::start([(
        "/9.9.9.9".to_owned(),
        Route::json(429, r#"{"error":"rate limit exceeded"}"#).header("Retry-After", "1"),
    )])
    .await;
    let client = stub.client().no_cache().retries(1).build().expect("build");

    let start = Instant::now();
    client.lookup("9.9.9.9").await.expect_err("the lookup should still have failed");

    assert_eq!(stub.count(), 2);
    // The header, not the backoff schedule, decides the wait.
    assert!(start.elapsed() >= Duration::from_secs(1), "waited {:?}", start.elapsed());
}

/// An HTTP date comes in three forms, and RFC 9110 has a recipient read all
/// three: RFC 850's and asctime's were read as no date at all, so a throttle
/// dated in either was a spent quota, and `+1` was read as a second (5.4.0,
/// measured 2026-10-09). What only a general date or number parser would read
/// stays a spent quota, from the API and from object storage alike.
#[tokio::test]
async fn a_retry_after_is_seconds_or_an_http_date_and_nothing_else() {
    // Past dates, so each wait is zero.
    let throttles = [
        "0",
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sunday, 06-Nov-94 08:49:37 GMT",
        "Sun Nov  6 08:49:37 1994",
    ];
    // An RFC 2822 parser also read each of the dated ones here, another zone,
    // no day name, a two-digit year or no seconds among them (5.9.0), so a
    // `PST` date was waited out eight hours late.
    let spent = [
        "+1",
        "-1",
        "x",
        "tomorrow",
        "+1 day",
        "1e400",
        "0x10",
        "1_0",
        "1e3",
        "1.5",
        "Sun, 06 Nov 1994 08:49:37 +0500",
        "Sun, 06 Nov 1994 08:49:37 -0000",
        "Sun, 06 Nov 1994 08:49:37 PST",
        "Sun, 06 Nov 1994 08:49:37 UT",
        "Sun, 06 Nov 1994 08:49:37 Z",
        "06 Nov 1994 08:49:37 GMT",
        "Sun, 6 Nov 1994 08:49:37 GMT",
        "Sun, 06 Nov 94 08:49:37 GMT",
        "Sun, 06 Nov 1994 08:49 GMT",
        "sun, 06 nov 1994 08:49:37 gmt",
        "Sun, 06 Nov 1994 08:49:37 GMT (comment)",
        "Sun, 06-Nov-94 08:49:37 GMT",
        "Sun Nov 6 08:49:37 1994",
        "Sun, 31 Nov 1994 08:49:37 GMT",
    ];
    for (value, want, requests) in throttles
        .into_iter()
        .map(|value| (value, ErrorKind::RateLimited, 2))
        .chain(spent.into_iter().map(|value| (value, ErrorKind::QuotaExceeded, 1)))
    {
        let stub = Stub::start([]).await;
        let throttled = Route::json(429, r#"{"error":"slow down"}"#).header("Retry-After", value);
        stub.sequence("/45.83.91.1", [throttled.clone(), throttled]);
        let client = stub.client().no_cache().retries(1).build().expect("build");
        let err = client.lookup("45.83.91.1").await.expect_err("still throttled");
        assert_eq!(err.kind(), want, "Retry-After {value}: {err}");
        assert_eq!(stub.count(), requests, "Retry-After {value}");

        let stub = Stub::start([]).await;
        let object = format!("{}/object", stub.base_url);
        stub.route("/api/v1/database/download", Route::json(302, "").header("Location", &object));
        let throttled = Route::json(429, "").header("Retry-After", value);
        stub.sequence("/object", [throttled.clone(), throttled]);
        let client = stub.client().retries(1).build().expect("build");
        let database = client.database();
        let err = database
            .download_bytes("vpn_ip", DatabaseFormat::Csvgz)
            .await
            .expect_err("still throttled");
        assert_eq!(err.kind(), want, "object storage's Retry-After {value}: {err}");
        let tries = stub.calls().iter().filter(|path| *path == "/object").count();
        assert_eq!(tries, requests, "object storage's Retry-After {value}");
    }
}

#[tokio::test]
async fn is_bogon_is_on_the_client_and_agrees_with_the_standalone_function() {
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");
    for case in support::corpus::load().is_bogon {
        assert_eq!(client.is_bogon(&case.ip), case.expect, "{} ({})", case.ip, case.why);
        assert_eq!(client.is_bogon(&case.ip), vpndetection::is_bogon(&case.ip), "{}", case.ip);
    }
}

/// The single most important semantic in the library, asserted natively rather
/// than through the corpus's JSON view: a plan that omits a field leaves `None`,
/// and a plan that includes it answers `Some(false)`.
#[tokio::test]
async fn absent_and_false_are_different_values() {
    let stub = Stub::start([
        ("/1.1.1.1".to_owned(), Route::ok(r#"{"ip":"1.1.1.1","is_vpn":false}"#)),
        ("/8.8.4.4".to_owned(), Route::ok(r#"{"ip":"8.8.4.4","is_vpn":false,"is_hosting":false}"#)),
    ])
    .await;
    let client = stub.client().build().expect("build");

    let free = client.lookup("1.1.1.1").await.expect("lookup");
    assert_eq!(free.is_hosting, None, "a field the plan omits must be None");
    assert!(!free.is_hosting_or_false());

    let served = client.lookup("8.8.4.4").await.expect("lookup");
    assert_eq!(served.is_hosting, Some(false), "a checked-and-no answer must be Some(false)");
    assert!(!served.is_hosting_or_false());
}

#[tokio::test]
async fn or_false_readers_coalesce_an_absent_flag() {
    let stub = Stub::start([(
        "/45.83.91.1".to_owned(),
        Route::ok(r#"{"ip":"45.83.91.1","is_vpn":true,"is_hosting":true,"is_tor":false}"#),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("lookup");

    assert_eq!(result.is_vpn, Some(true), "the wire answer reads straight off the result");
    assert!(result.is_hosting_or_false());
    assert!(!result.is_tor_or_false(), "a present false flag reads as false");
    assert!(!result.is_dcproxy_or_false(), "an absent flag reads as false");
    assert_eq!(result.is_dcproxy, None, "the reader must not populate what it reads");
}

/// The download endpoint answers 302 to object storage, and the dataset behind
/// it runs to gigabytes. The origin here PROMISES 8 GiB, so a client that
/// follows the redirect is caught by the request count rather than by the wait.
#[tokio::test]
async fn download_url_returns_the_redirect_rather_than_following_it() {
    let stub = Stub::start([]).await;
    let location = format!("{}/huge.mmdb", stub.base_url);
    stub.route("/api/v1/database/download", Route::json(302, "").header("Location", &location));
    stub.route("/huge.mmdb", Route::ok("").promising(8 * 1024 * 1024 * 1024));
    let client = stub.client().api_key("key").build().expect("build");

    let url = client
        .database()
        .download_url("vpn_ip_extended_v1", DatabaseFormat::Mmdb)
        .await
        .expect("download_url");

    assert_eq!(url, location);
    assert_eq!(
        stub.calls(),
        vec!["/api/v1/database/download"],
        "the redirect must not be followed"
    );
}

/// reqwest follows redirects by DEFAULT and the policy is a client-level setting
/// with no per-request override, so a caller-supplied client is the one way this
/// can still go wrong. It is refused rather than silently downloaded.
#[tokio::test]
async fn a_redirect_following_http_client_is_refused_not_obeyed() {
    let stub = Stub::start([]).await;
    let location = format!("{}/huge.mmdb", stub.base_url);
    stub.route("/api/v1/database/download", Route::json(302, "").header("Location", &location));
    stub.route("/huge.mmdb", Route::ok("").promising(8 * 1024 * 1024 * 1024));
    let client =
        stub.client().api_key("key").http_client(reqwest::Client::new()).build().expect("build");

    let err = client
        .database()
        .download_url("vpn_ip_extended_v1", DatabaseFormat::Mmdb)
        .await
        .expect_err("a followed redirect has no Location left to return");

    assert!(err.message().contains("redirect::Policy::none"), "{}", err.message());
}

/// A 2xx a call cannot read is no answer: the server_error an outage is,
/// carrying the status, and retried like one. download_url read every 2xx as a
/// redirect a caller's client had followed, a bad_request sent once (5.4.0,
/// measured 2026-10-09), and download_bytes, which asks for the link first,
/// inherited it.
#[tokio::test]
async fn an_answer_a_call_cannot_read_is_a_retried_server_error() {
    const BODIES: [(&str, &str); 9] = [
        ("an HTML page", "<html>gateway</html>"),
        ("a cut-off body", r#"{"ip":"9.9.9.9","is_v"#),
        ("an empty body", ""),
        ("an array", "[]"),
        ("a string", r#""x""#),
        ("null", "null"),
        ("an empty object", "{}"),
        (
            "members of the wrong type",
            r#"{"ip":9,"is_vpn":"yes","results":[],"databases":{},"checksums":[],"downloads":"x","id":5,"org_id":5}"#,
        ),
        (
            "entries without their members",
            r#"{"results":{"9.9.9.9":{}},"errors":{},"databases":[{}],"checksums":{},"downloads":[{}],"id":"x","format":"csvgz","apikey":{}}"#,
        ),
    ];
    const CALLS: [(&str, &str); 10] = [
        ("lookup", "/9.9.9.9"),
        ("my_ip", "/myip"),
        ("my_entitlement", "/api/v1/entitlement"),
        ("lookup_batch", "/batch"),
        ("list", "/api/v1/database/list"),
        ("metadata", "/api/v1/database/metadata"),
        ("checksums", "/api/v1/database/checksum"),
        ("downloads", "/api/v1/database/downloads"),
        ("download_url", "/api/v1/database/download"),
        ("download_bytes", "/api/v1/database/download"),
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut cases = tokio::task::JoinSet::new();
    for (call, path) in CALLS {
        for (name, body) in BODIES {
            cases.spawn(async move {
                let stub = Stub::start([]).await;
                stub.sequence(path, [Route::ok(body), Route::ok(body), Route::ok(body)]);
                let client =
                    stub.client().api_key("key").no_cache().retries(2).build().expect("build");
                let db = client.database();
                let outcome = match call {
                    "lookup" => client.lookup("9.9.9.9").await.map(drop),
                    "my_ip" => client.my_ip().await.map(drop),
                    "my_entitlement" => client.my_entitlement().await.map(drop),
                    "lookup_batch" => {
                        let mut answers =
                            client.lookup_batch(["9.9.9.9"], BatchOptions::new()).await;
                        answers.swap_remove("9.9.9.9").expect("answered").map(drop)
                    }
                    "list" => db.list().await.map(drop),
                    "metadata" => db.metadata("vpn_ip_v1").await.map(drop),
                    "checksums" => db.checksums("vpn_ip_v1", DatabaseFormat::Csvgz).await.map(drop),
                    "downloads" => db.downloads(None).await.map(drop),
                    "download_url" => {
                        db.download_url("vpn_ip_v1", DatabaseFormat::Csvgz).await.map(drop)
                    }
                    _ => db.download_bytes("vpn_ip_v1", DatabaseFormat::Csvgz).await.map(drop),
                };
                let Err(err) = outcome else { panic!("{call}, {name}: returned an answer") };
                assert_eq!(err.kind(), ErrorKind::ServerError, "{call}, {name}: {err}");
                assert_eq!(err.status(), Some(200), "{call}, {name}: the status");
                // A batch answer whose maps read fails only the entry it cannot
                // read, which is not sent again.
                let sends = if call == "lookup_batch" && name == "entries without their members" {
                    1
                } else {
                    3
                };
                assert_eq!(stub.count(), sends, "{call}, {name}: retried like an outage");
            });
        }
    }
    while let Some(case) = cases.join_next().await {
        case.expect("case");
    }
}

/// A batch entry, or an entry's error, this version cannot read is that
/// address's error alone: the rest of the chunk is answered, and the chunk is
/// sent once. Through 5.9.5 one failed every address in its chunk, retried.
#[tokio::test]
async fn a_batch_entry_it_cannot_read_fails_only_its_address() {
    const SERVED: &str = r#""8.8.4.4":{"ip":"8.8.4.4","is_vpn":false}"#;
    let entries = [
        (
            "a member of the wrong type",
            format!(
                r#""results":{{"9.9.9.9":{{"ip":"9.9.9.9","is_vpn":"yes"}},{SERVED}}},"errors":{{}}"#
            ),
        ),
        (
            "an entry without its members",
            format!(r#""results":{{"9.9.9.9":{{}},{SERVED}}},"errors":{{}}"#),
        ),
        ("a null entry", format!(r#""results":{{"9.9.9.9":null,{SERVED}}},"errors":{{}}"#)),
        (
            "an entry that is no object",
            format!(r#""results":{{"9.9.9.9":5,{SERVED}}},"errors":{{}}"#),
        ),
        (
            "an entry error that is no object",
            format!(r#""results":{{{SERVED}}},"errors":{{"9.9.9.9":5}}"#),
        ),
        (
            "an entry error written as an array of its members",
            format!(r#""results":{{{SERVED}}},"errors":{{"9.9.9.9":[400,"x"]}}"#),
        ),
        (
            "an entry error without its status",
            format!(r#""results":{{{SERVED}}},"errors":{{"9.9.9.9":{{"error":"x"}}}}"#),
        ),
    ];
    for (name, entries) in entries {
        let stub = Stub::start([]).await;
        stub.sequence("/batch", [Route::ok(format!("{{{entries}}}"))]);
        let client = stub.client().api_key("key").retries(2).build().expect("build");

        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;

        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("{name}: read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{name}: {err}");
        assert_eq!(err.status(), Some(200), "{name}: the status");
        let served = answers.swap_remove("8.8.4.4").expect("answered").expect(name);
        assert_eq!(served.is_vpn, Some(false), "{name}: the other entry");
        assert_eq!(stub.count(), 1, "{name}: the chunk sent again");
        client.lookup("8.8.4.4").await.expect("the served entry, from the cache");
        assert_eq!(stub.count(), 1, "{name}: the served entry was not cached");
    }
}

/// The AS's `country` and `rpki_status` stay `Option<String>` until a major,
/// while the API serves both on every answer that carries the AS: an answer
/// without one, or with a null there, is one this client cannot read, retried
/// like an outage, and a batch entry fails alone. An answer with no AS at all
/// is still read.
#[tokio::test]
async fn an_as_without_its_country_or_rpki_status_is_a_retried_server_error() {
    const AS: &str = r#""asn":15169,"name":"Google LLC","domain":"google.com","type":"hosting","prefix":"66.249.64.0/20""#;
    let answer =
        |ip: &str, rest: &str| format!(r#"{{"ip":"{ip}","is_vpn":false,"asn":{{{AS}{rest}}}}}"#);
    let well_formed = answer("9.9.9.9", r#","country":"US","rpki_status":"valid""#);
    let stub = Stub::start([
        ("/9.9.9.9".to_owned(), Route::ok(well_formed.clone())),
        ("/8.8.4.4".to_owned(), Route::ok(r#"{"ip":"8.8.4.4","is_vpn":false}"#)),
    ])
    .await;
    let client = stub.client().no_cache().retries(0).build().expect("build");
    let read = client.lookup("9.9.9.9").await.expect("the well-formed answer");
    let asn = read.asn.as_deref().expect("its AS");
    assert_eq!((asn.country.as_deref(), asn.rpki_status.as_deref()), (Some("US"), Some("valid")));
    assert!(client.lookup("8.8.4.4").await.expect("an answer with no AS").asn.is_none());

    let cases = [
        ("no country", r#","rpki_status":"valid""#),
        ("no rpki_status", r#","country":"US""#),
        ("a null country", r#","country":null,"rpki_status":"valid""#),
        ("a null rpki_status", r#","country":"US","rpki_status":null"#),
    ];
    for (name, rest) in cases {
        let body = answer("9.9.9.9", rest);
        for (call, path) in [("lookup", "/9.9.9.9"), ("my_ip", "/myip")] {
            let stub = Stub::start([]).await;
            stub.sequence(path, [Route::ok(&body), Route::ok(&body), Route::ok(&body)]);
            let client = stub.client().no_cache().retries(2).build().expect("build");
            let outcome = match call {
                "lookup" => client.lookup("9.9.9.9").await,
                _ => client.my_ip().await,
            };
            let Err(err) = outcome else { panic!("{call}, {name}: read as an answer") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{call}, {name}: {err}");
            assert_eq!(err.status(), Some(200), "{call}, {name}: the status");
            assert_eq!(stub.count(), 3, "{call}, {name}: retried like an outage");
        }

        let stub = Stub::start([]).await;
        let served = answer("8.8.4.4", r#","country":"US","rpki_status":"valid""#);
        let entries =
            format!(r#"{{"results":{{"9.9.9.9":{body},"8.8.4.4":{served}}},"errors":{{}}}}"#);
        stub.sequence("/batch", [Route::ok(entries)]);
        let client = stub.client().api_key("key").retries(2).build().expect("build");
        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;
        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("lookup_batch, {name}: read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "lookup_batch, {name}: {err}");
        assert_eq!(err.status(), Some(200), "lookup_batch, {name}: the status");
        answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
    }
}

/// The network's `type` is a paid plan's: a free plan's answer carries none, and
/// it reads `None`, never `""`, from a lookup, my_ip, the cache and a batch entry
/// alike. One that serves it reads as served.
#[tokio::test]
async fn an_answer_without_the_networks_type_reads_it_absent() {
    let answer = |ip: &str, kind: &str| {
        format!(
            r#"{{"ip":"{ip}","is_vpn":false,"asn":{{"asn":15169,"name":"Google LLC","domain":"google.com"{kind},"prefix":"66.249.64.0/20","country":"US","rpki_status":"valid"}}}}"#
        )
    };
    let served = answer("66.249.66.1", r#","type":"hosting""#);
    let keyless = answer("45.83.91.1", "");
    let stub = Stub::start([
        ("/66.249.66.1".to_owned(), Route::ok(served)),
        ("/45.83.91.1".to_owned(), Route::ok(keyless.clone())),
        ("/myip".to_owned(), Route::ok(keyless)),
        ("/8.8.4.4".to_owned(), Route::ok(answer("8.8.4.4", ""))),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");
    let kind = |lookup: &vpndetection::Lookup| {
        lookup.asn.as_deref().expect("its AS").r#type.clone().unwrap_or_else(|| "<none>".to_owned())
    };

    let paid = client.lookup("66.249.66.1").await.expect("lookup");
    assert_eq!(kind(&paid), "hosting", "a served type reads as served");
    let lookup = client.lookup("45.83.91.1").await.expect("an answer without the type");
    assert_eq!(lookup.asn.as_deref().expect("its AS").r#type, None, "an absent type reads absent");
    assert_eq!(
        lookup.asn.as_deref().expect("its AS").name,
        "Google LLC",
        "the rest reads as served"
    );
    let myip = client.my_ip().await.expect("my_ip without the type");
    assert_eq!(kind(&myip), "<none>", "my_ip reads it absent");
    let again = client.lookup("45.83.91.1").await.expect("from the cache");
    assert_eq!(kind(&again), "<none>", "a cached answer reads it absent");

    let mut batch =
        client.lookup_batch(["66.249.66.1", "8.8.4.4"], BatchOptions::new().concurrency(1)).await;
    let paid = batch.swap_remove("66.249.66.1").expect("answered").expect("a batch entry");
    assert_eq!(kind(&paid), "hosting", "a batch entry that serves it");
    let plain = batch.swap_remove("8.8.4.4").expect("answered").expect("a batch entry");
    assert_eq!(kind(&plain), "<none>", "a batch entry without it");
}

/// A network type the wire does serve is read as strictly as ever: no number,
/// boolean, list or object stands in for the string.
#[tokio::test]
async fn a_network_type_that_is_no_string_is_a_retried_server_error() {
    let wrong = [
        ("a number", serde_json::json!(1)),
        ("a boolean", serde_json::json!(true)),
        ("a list", serde_json::json!(["hosting"])),
        ("an object", serde_json::json!({})),
    ];
    let answer = |ip: &str, kind: serde_json::Value| {
        serde_json::json!({ "ip": ip, "is_vpn": false, "asn": {
            "asn": 15169, "name": "Google LLC", "domain": "google.com", "type": kind,
            "prefix": "66.249.64.0/20", "country": "US", "rpki_status": "valid" } })
    };
    for (name, value) in wrong {
        let body = answer("9.9.9.9", value);
        for (call, path) in [("lookup", "/9.9.9.9"), ("my_ip", "/myip")] {
            let stub = Stub::start([]).await;
            stub.sequence(path, [Route::ok(body.to_string()), Route::ok(body.to_string())]);
            let client = stub.client().no_cache().retries(1).build().expect("build");
            let outcome = match call {
                "lookup" => client.lookup("9.9.9.9").await,
                _ => client.my_ip().await,
            };
            let Err(err) = outcome else { panic!("{call}, {name}: read as an answer") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{call}, {name}: {err}");
            assert_eq!(err.status(), Some(200), "{call}, {name}: the status");
            assert_eq!(stub.count(), 2, "{call}, {name}: retried like an outage");
        }

        let stub = Stub::start([]).await;
        let results =
            serde_json::json!({ "9.9.9.9": body, "8.8.4.4": answer("8.8.4.4", "isp".into()) });
        let entries = serde_json::json!({ "results": results, "errors": {} });
        stub.sequence("/batch", [Route::ok(entries.to_string())]);
        let client = stub.client().retries(0).build().expect("build");
        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;
        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("lookup_batch, {name}: read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "lookup_batch, {name}: {err}");
        answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
    }
}

/// An answer with `cap_reached` true has the basics only: a lookup, my_ip, a cache
/// hit and a batch entry each raise `quota_exceeded`, never retried, with the
/// answer as the error's result, where `is_vpn` and the network's `type` are
/// absent rather than `false` and `""`.
#[tokio::test]
async fn a_capped_answer_raises_quota_exceeded_with_its_basics() {
    let basics = |ip: &str| {
        format!(
            r#"{{"ip":"{ip}","is_relay":false,"is_tor":false,"asn":{{"asn":9009,"name":"M247","domain":"m247.com","prefix":"146.70.116.0/24","country":"US","rpki_status":"valid"}},"cap_reached":true}}"#
        )
    };
    let stub = Stub::start([
        (
            "/66.249.66.1".to_owned(),
            Route::ok(r#"{"ip":"66.249.66.1","is_vpn":true,"cap_reached":false}"#),
        ),
        ("/45.83.91.1".to_owned(), Route::ok(basics("45.83.91.1"))),
        ("/myip".to_owned(), Route::ok(basics("45.83.91.1"))),
        ("/8.8.4.4".to_owned(), Route::ok(basics("8.8.4.4"))),
    ])
    .await;
    let client = stub.client().api_key("key").retries(3).build().expect("build");
    let raised = |outcome: Result<vpndetection::Lookup, vpndetection::Error>, what: &str| {
        let err = outcome.expect_err(what);
        assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{what}");
        assert!(!err.retryable(), "{what}: never retried");
        assert_eq!(err.status(), Some(200), "{what}");
        assert_eq!(
            err.message(),
            "the organization's quota is used up; this answer has the basics",
            "{what}"
        );
        assert_eq!(
            err.to_string(),
            format!("vpndetection: quota_exceeded (HTTP 200): {}", err.message())
        );
        let result = err.result().unwrap_or_else(|| panic!("{what}: no result")).clone();
        assert_eq!(result.cap_reached, Some(true), "{what}");
        assert_eq!(result.is_vpn, None, "{what}: the basics hold no is_vpn");
        assert_eq!(result.asn.as_deref().expect("its AS").r#type, None, "{what}: nor the type");
        assert_eq!(result.is_relay, Some(false), "{what}: the rest reads as served");
        result
    };

    let served = client.lookup("66.249.66.1").await.expect("an answer with cap_reached false");
    assert_eq!(served.is_vpn, Some(true), "a served is_vpn reads as served");
    raised(client.lookup("45.83.91.1").await, "lookup");
    assert_eq!(stub.count(), 2, "a capped answer is sent once however many retries");
    raised(client.lookup("45.83.91.1").await, "the cache hit");
    assert_eq!(stub.count(), 2, "the second lookup of an address is a cache hit");
    raised(client.my_ip().await, "my_ip");

    let mut batch =
        client.lookup_batch(["66.249.66.1", "8.8.4.4"], BatchOptions::new().concurrency(1)).await;
    let served = batch.swap_remove("66.249.66.1").expect("answered").expect("a batch entry");
    assert_eq!(served.is_vpn, Some(true), "a batch entry that serves it");
    let capped = batch.swap_remove("8.8.4.4").expect("answered");
    assert_eq!(raised(capped, "a batch entry").ip, "8.8.4.4");
}

/// A bogon never raises, and neither does an answer that is not capped: one with
/// `cap_reached` false, and one to no key, which carries no flag at all.
#[tokio::test]
async fn a_bogon_and_an_uncapped_answer_never_raise() {
    let stub = Stub::start([
        (
            "/1.1.1.1".to_owned(),
            Route::ok(r#"{"ip":"1.1.1.1","is_vpn":false,"cap_reached":false}"#),
        ),
        ("/8.8.4.4".to_owned(), Route::ok(r#"{"ip":"8.8.4.4","is_vpn":false}"#)),
    ])
    .await;
    let client = stub.client().build().expect("build");

    assert!(client.lookup("10.0.0.1").await.expect("a bogon").is_bogon);
    assert_eq!(client.lookup("1.1.1.1").await.expect("uncapped").cap_reached, Some(false));
    assert_eq!(client.lookup("8.8.4.4").await.expect("keyless").cap_reached, None);
    assert_eq!(stub.count(), 2);
}

/// An `is_vpn` the wire does serve is read as strictly as ever: no number,
/// string, list or object stands in for the boolean.
#[tokio::test]
async fn an_is_vpn_that_is_no_boolean_is_a_retried_server_error() {
    let wrong = [
        ("a number", serde_json::json!(1)),
        ("a string", serde_json::json!("yes")),
        ("a list", serde_json::json!([true])),
        ("an object", serde_json::json!({})),
    ];
    for (name, value) in wrong {
        let body = serde_json::json!({ "ip": "9.9.9.9", "is_vpn": value });
        for (call, path) in [("lookup", "/9.9.9.9"), ("my_ip", "/myip")] {
            let stub = Stub::start([]).await;
            stub.sequence(path, [Route::ok(body.to_string()), Route::ok(body.to_string())]);
            let client = stub.client().no_cache().retries(1).build().expect("build");
            let outcome = match call {
                "lookup" => client.lookup("9.9.9.9").await,
                _ => client.my_ip().await,
            };
            let Err(err) = outcome else { panic!("{call}, {name}: read as an answer") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{call}, {name}: {err}");
            assert_eq!(err.status(), Some(200), "{call}, {name}: the status");
            assert_eq!(stub.count(), 2, "{call}, {name}: retried like an outage");
        }

        let stub = Stub::start([]).await;
        let results = serde_json::json!({ "9.9.9.9": body, "8.8.4.4": {"ip": "8.8.4.4"} });
        let entries = serde_json::json!({ "results": results, "errors": {} });
        stub.sequence("/batch", [Route::ok(entries.to_string())]);
        let client = stub.client().retries(0).build().expect("build");
        let mut answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;
        let Err(err) = answers.swap_remove("9.9.9.9").expect("answered") else {
            panic!("lookup_batch, {name}: read as an answer")
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "lookup_batch, {name}: {err}");
        answers.swap_remove("8.8.4.4").expect("answered").expect("the other entry");
    }
}

/// A 429 without `Retry-After` is a lookup with no key past its address's
/// quota: sent once however many retries are allowed, and the API's message
/// reaches the caller as `quota_exceeded`. A batch is refused whole, so every
/// address carries that error.
#[tokio::test]
async fn a_keyless_lookup_past_its_quota_is_sent_once() {
    const SPENT: &str = "this address's quota without an API key is used until it resets; a free key answers on: https://app.vpndetection.io/auth/signup?utm_source=api&utm_medium=referral&utm_campaign=keyless-limit";
    let body = serde_json::json!({ "error": SPENT }).to_string();

    let stub = Stub::start([("/9.9.9.9".to_owned(), Route::json(429, body.clone()))]).await;
    let client = stub.client().no_cache().retries(5).build().expect("build");
    let err = client.lookup("9.9.9.9").await.expect_err("a spent quota");
    assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{err}");
    assert!(!err.retryable(), "a spent quota is never worth another attempt");
    assert!(err.message().contains(SPENT), "the API's message reaches the caller: {err}");
    assert_eq!(stub.count(), 1, "the lookup was sent more than once");

    let stub = Stub::start([]).await;
    stub.sequence("/batch", [Route::json(429, body.clone()), Route::json(429, body)]);
    let client = stub.client().no_cache().retries(5).build().expect("build");
    let answers = client.lookup_batch(["9.9.9.9", "8.8.4.4"], BatchOptions::new()).await;
    assert_eq!(answers.len(), 2, "every address is answered");
    for (ip, answer) in answers {
        let err = answer.expect_err(&ip);
        assert_eq!(err.kind(), ErrorKind::QuotaExceeded, "{ip}: {err}");
        assert!(err.message().contains(SPENT), "{ip}: the API's message is kept: {err}");
    }
    assert_eq!(stub.count(), 1, "the batch was sent more than once");
}

/// A date member is read only in the form its `format` names, on a day and at
/// a time that exist. chrono's own reader took `2026-10-5`, ` 2026-10-20`,
/// `+0500`, a space for the `T` and a leap second as some date through 5.9.0,
/// in a lookup's `last_seen` and the entitlement's window alike.
#[tokio::test]
async fn a_date_in_any_other_form_is_a_retried_server_error() {
    const DATE_TIMES: [&str; 12] = [
        "x",
        "tomorrow",
        "2026-02-30T00:00:00Z",
        "2026-10-20T24:00:00Z",
        "2026-10-20T10:00:00",
        "2026-10-20",
        "2026-10-20 10:00:00Z",
        "2026-10-20T10:00:00Z\\n",
        "2026-10-20T10:00:00+0500",
        "2026-10-20T23:59:60Z",
        " 2026-10-20T10:00:00Z",
        "+002026-10-20T10:00:00Z",
    ];
    const DATES: [&str; 8] = [
        "x",
        "2026-02-30",
        "2026-10-5",
        "2026-1-05",
        " 2026-10-20",
        "+2026-10-20",
        "-0001-10-20",
        "2026-10-20T00:00:00Z",
    ];
    let mut cases = Vec::new();
    for value in DATE_TIMES {
        cases.push(("/api/v1/database/list", value, family(value)));
        cases.push(("/api/v1/database/downloads", value, attempt(value)));
        let window = ENTITLEMENT_BODY.replace("2026-09-04T07:00:00Z", value);
        cases.push(("/api/v1/entitlement", value, window));
        let expires =
            ENTITLEMENT_BODY.replace(r#""expires": null"#, &format!(r#""expires": "{value}""#));
        cases.push(("/api/v1/entitlement", value, expires));
    }
    for value in DATES {
        cases.push(("/api/v1/database/metadata", value, metadata(value)));
        cases.push(("/9.9.9.9", value, seen("vpn", "last_seen", value)));
        cases.push(("/9.9.9.9", value, seen("dcproxy", "first_seen", value)));
        cases.push(("/9.9.9.9", value, seen("ispproxy", "first_seen", value)));
        cases.push(("/9.9.9.9", value, seen("ispproxy", "last_seen", value)));
        cases.push(("/9.9.9.9", value, seen("pubproxy", "last_seen", value)));
    }
    // Each case waits out two backoffs, so they run side by side.
    let mut checks = tokio::task::JoinSet::new();
    for (path, value, body) in cases {
        checks.spawn(async move {
            let stub = Stub::start([(path.to_owned(), Route::ok(body))]).await;
            let client = stub.client().api_key("key").no_cache().retries(2).build().expect("build");
            let db = client.database();
            let outcome = match path {
                "/api/v1/database/list" => db.list().await.map(drop),
                "/api/v1/database/downloads" => db.downloads(None).await.map(drop),
                "/api/v1/database/metadata" => db.metadata("vpn_ip_v1").await.map(drop),
                "/api/v1/entitlement" => client.my_entitlement().await.map(drop),
                _ => client.lookup("9.9.9.9").await.map(drop),
            };
            let Err(err) = outcome else { panic!("{path}: {value:?} read as a date") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{path}, {value:?}: {err}");
            assert_eq!(err.status(), Some(200), "{path}, {value:?}: the status");
            assert_eq!(stub.count(), 3, "{path}, {value:?}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("check");
    }
}

/// The forms the spec names still read, and an optional date may be absent.
#[tokio::test]
async fn a_date_in_its_own_form_reads() {
    let stub = Stub::start([
        ("/api/v1/database/list".to_owned(), Route::ok(family("2026-09-04T10:00:00.5-08:30"))),
        ("/api/v1/database/metadata".to_owned(), Route::ok(metadata("2028-02-29"))),
        ("/9.9.9.9".to_owned(), Route::ok(seen("vpn", "last_seen", "2026-10-20"))),
        ("/7.7.7.7".to_owned(), Route::ok(seen("ispproxy", "first_seen", "2026-02-28"))),
        ("/1.1.1.1".to_owned(), Route::ok(r#"{"ip":"1.1.1.1","is_vpn":true,"vpn":{}}"#)),
    ])
    .await;
    let client = stub.client().api_key("key").build().expect("build");
    let db = client.database();

    let starts = db.list().await.expect("list")[0].starts.expect("starts");
    assert_eq!(starts.to_rfc3339(), "2026-09-04T10:00:00.500-08:30");
    assert_eq!(db.metadata("vpn_ip_v1").await.expect("metadata").updated.to_string(), "2028-02-29");
    let seen = client.lookup("9.9.9.9").await.expect("lookup");
    assert_eq!(
        seen.vpn.as_ref().and_then(|v| v.last_seen).map(|d| d.to_string()).as_deref(),
        Some("2026-10-20")
    );
    let isp = client.lookup("7.7.7.7").await.expect("lookup");
    let isp = isp.ispproxy.as_ref().expect("ispproxy");
    assert_eq!(isp.first_seen.map(|d| d.to_string()).as_deref(), Some("2026-02-28"));
    assert_eq!(isp.last_seen, None, "an optional date may be absent");
    let bare = client.lookup("1.1.1.1").await.expect("lookup");
    assert_eq!(bare.vpn.as_ref().expect("vpn").last_seen, None);
}

/// RFC 3339 lets a date-time's `T` and `Z` be lowercase, and through 5.9.3 one
/// in that case failed the call as an unreadable answer.
#[tokio::test]
async fn a_lowercase_t_or_z_in_a_date_time_reads() {
    for value in ["2026-09-04t10:00:00Z", "2026-09-04T10:00:00z", "2026-09-04t10:00:00.5z"] {
        let window = ENTITLEMENT_BODY
            .replace("2026-09-04T07:00:00Z", value)
            .replace(r#""expires": null"#, &format!(r#""expires": "{value}""#));
        let stub = Stub::start([
            ("/api/v1/database/list".to_owned(), Route::ok(family(value))),
            ("/api/v1/database/downloads".to_owned(), Route::ok(attempt(value))),
            ("/api/v1/entitlement".to_owned(), Route::ok(window)),
        ])
        .await;
        let client = stub.client().api_key("key").no_cache().retries(0).build().expect("build");
        let db = client.database();
        let at = |d: chrono::DateTime<chrono::FixedOffset>| d.timestamp_millis();
        let want = if value.contains('.') { 1_788_516_000_500 } else { 1_788_516_000_000 };

        let starts = db.list().await.expect("list")[0].starts.expect("starts");
        assert_eq!(at(starts), want, "{value:?}: starts");
        assert_eq!(at(db.downloads(None).await.expect("downloads")[0].created), want, "{value:?}");
        client.my_entitlement().await.expect(value);
        assert_eq!(stub.count(), 3, "{value:?}: each read at once");
    }
}

/// A `sample` row is an object, and the generator reads one as any JSON value,
/// so a row of `1`, `"x"`, `[]`, `true` or `null` came back as the answer
/// through 5.9.4.
#[tokio::test]
async fn a_sample_row_that_is_no_object_is_a_retried_server_error() {
    const ROWS: [&str; 6] = ["1", r#""x""#, "[]", "[1,2]", "true", "null"];
    let sampled = |row: &str| {
        format!(
            r#"{{"id":"vpn_ip_v1","updated":"2026-10-20","entries":2,"schema":{{}},"size":{{"csvgz":1}},"sample":{{"csvgz":[{{"ip":"1.1.1.1"}},{row}]}}}}"#
        )
    };
    // Each case waits out two backoffs, so they run side by side.
    let mut checks = tokio::task::JoinSet::new();
    for row in ROWS {
        let body = sampled(row);
        checks.spawn(async move {
            let stub =
                Stub::start([("/api/v1/database/metadata".to_owned(), Route::ok(body))]).await;
            let client = stub.client().api_key("key").retries(2).build().expect("build");
            let Err(err) = client.database().metadata("vpn_ip_v1").await else {
                panic!("{row}: read as a sample row")
            };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{row}: {err}");
            assert_eq!(err.status(), Some(200), "{row}: the status");
            assert_eq!(stub.count(), 3, "{row}: retried like an outage");
        });
    }
    while let Some(check) = checks.join_next().await {
        check.expect("case");
    }

    let stub = Stub::start([(
        "/api/v1/database/metadata".to_owned(),
        Route::ok(sampled(r#"{"ip":"8.8.8.8"}"#)),
    )])
    .await;
    let client = stub.client().api_key("key").build().expect("build");
    let meta = client.database().metadata("vpn_ip_v1").await.expect("metadata");
    let sample = meta.sample.expect("the sample");
    assert_eq!(
        sample["csvgz"],
        [serde_json::json!({"ip": "1.1.1.1"}), serde_json::json!({"ip": "8.8.8.8"})]
    );
}

fn family(starts: &str) -> String {
    format!(
        r#"{{"databases":[{{"base":"vpn_ip","name":"VPN IP","summary":"s","standing":"licensed","open":false,"in_term":true,"license_type":"standard","starts":"{starts}","expires":null,"renews_at":null,"notice_due_at":null,"versions":[]}}]}}"#
    )
}

fn attempt(created: &str) -> String {
    format!(
        r#"{{"downloads":[{{"dataset_id":"vpn_ip_v1","format":"csvgz","outcome":"ok","sample":false,"open":true,"bytes":1,"http_status":302,"apikey_id":null,"client_ip":null,"user_agent":null,"created":"{created}"}}]}}"#
    )
}

fn metadata(updated: &str) -> String {
    format!(
        r#"{{"id":"vpn_ip_v1","updated":"{updated}","entries":1,"schema":{{}},"size":{{"csvgz":1}}}}"#
    )
}

fn seen(detail: &str, member: &str, value: &str) -> String {
    format!(r#"{{"ip":"9.9.9.9","is_vpn":true,"{detail}":{{"{member}":"{value}"}}}}"#)
}

/// Which digests a dataset publishes is the API's choice, so the whole set comes
/// back. They nest under `checksums`, and reading a top-level `sha256` is how the
/// Node SDK shipped this broken in 1.0.x.
#[tokio::test]
async fn checksums_returns_the_whole_digest_set_from_under_its_key() {
    let stub = Stub::start([(
        "/api/v1/database/checksum".to_owned(),
        Route::ok(
            r#"{"id":"vpn_ip_extended_v1","format":"mmdb","checksums":{"md5":"m","sha1":"s1","sha256":"s256","sha512":"s512"}}"#,
        ),
    )])
    .await;
    let client = stub.client().api_key("key").build().expect("build");

    let sums = client
        .database()
        .checksums("vpn_ip_extended_v1", DatabaseFormat::Mmdb)
        .await
        .expect("checksums");

    assert_eq!(sums.md5.as_str(), "m");
    assert_eq!(sums.sha1.as_str(), "s1");
    assert_eq!(sums.sha256.as_str(), "s256");
    assert_eq!(sums.sha512.as_str(), "s512");
}

/// A license is held against a FAMILY, and the IDs a download takes are one
/// level further down still. The spec used to claim `{id, formats}` here, which
/// decoded into a family whose every field was empty, so list -> download was
/// broken in every SDK; the depth is pinned so it cannot silently go back.
#[tokio::test]
async fn the_database_list_unwraps_a_family_and_its_versions() {
    let stub = Stub::start([(
        "/api/v1/database/list".to_owned(),
        Route::ok(
            r#"{"databases":[{"base":"vpn_ip","name":"VPN IP","summary":"vpn_ip rows","starts":"2026-01-01T00:00:00.000Z","expires":null,"renews_at":null,"notice_due_at":null,"license_type":"standard","in_term":true,"standing":"licensed","open":false,"versions":[{"id":"vpn_ip_extended_v1","version":1,"formats":[{"format":"mmdb","bytes":1234}],"sample_formats":["csvgz"]}]}]}"#,
        ),
    )])
    .await;
    let client = stub.client().api_key("key").build().expect("build");

    let databases = client.database().list().await.expect("list");

    assert_eq!(databases.len(), 1);
    assert_eq!(databases[0].base, "vpn_ip");
    assert_eq!(databases[0].standing, Standing::Licensed);
    let version = &databases[0].versions[0];
    assert_eq!(version.id, "vpn_ip_extended_v1", "the ID a download takes lives on the VERSION");
    assert_eq!(version.version, 1);
    assert_eq!(version.formats[0].format, DatabaseFormat::Mmdb);
    assert_eq!(version.sample_formats.as_deref(), Some([DatabaseFormat::Csvgz].as_slice()));
}

/// A closed vocabulary in an ANSWER is the API's to extend, so a value this
/// release was not built with comes back as served, in `Other`, and the call
/// answers. Refusing it failed every installed copy the day the API added one
/// (5.14.0). A name spelled like a variant's or in another case is a value no
/// list holds, so it comes back as served too.
#[tokio::test]
async fn a_value_this_release_was_not_built_with_comes_back_as_served() {
    let stub = Stub::start([
        (
            "/api/v1/database/list".to_owned(),
            Route::ok(
                r#"{"databases":[{"base":"vpn_ip","name":"VPN IP","summary":"s","starts":"2026-01-01T00:00:00Z","expires":null,"renews_at":null,"notice_due_at":null,"license_type":"oem","in_term":true,"standing":"suspended","open":false,"versions":[{"id":"vpn_ip_v1","version":1,"formats":[{"format":"csvgz","bytes":1},{"format":"parquet","bytes":2},{"format":"Mmdb","bytes":3},{"format":"MMDB","bytes":4}],"sample_formats":["parquet"]}]}]}"#,
            ),
        ),
        (
            "/api/v1/database/downloads".to_owned(),
            Route::ok(
                r#"{"downloads":[{"dataset_id":"vpn_ip_v1","format":"parquet","outcome":"throttled","sample":false,"open":false,"bytes":null,"http_status":429,"apikey_id":null,"client_ip":null,"user_agent":null,"created":"2026-09-04T10:00:00Z"}]}"#,
            ),
        ),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");
    let database = client.database();

    let family = database.list().await.expect("list").remove(0);
    let attempt = database.downloads(None).await.expect("downloads").remove(0);

    assert_eq!(family.standing, Standing::Other("suspended".to_owned()));
    assert_eq!(family.license_type, Some(LicenseType::Other("oem".to_owned())));
    let version = &family.versions[0];
    assert_eq!(
        version.formats.iter().map(|size| size.format.clone()).collect::<Vec<_>>(),
        [
            DatabaseFormat::Csvgz,
            DatabaseFormat::Other("parquet".to_owned()),
            DatabaseFormat::Other("Mmdb".to_owned()),
            DatabaseFormat::Other("MMDB".to_owned()),
        ]
    );
    assert_eq!(
        version.sample_formats.as_deref(),
        Some([DatabaseFormat::Other("parquet".to_owned())].as_slice())
    );
    assert_eq!(attempt.format, "parquet");
    assert_eq!(attempt.outcome, DownloadOutcome::Other("throttled".to_owned()));

    // Both readers print the value as served, and serde sends it back as one.
    assert_eq!(
        [family.standing.as_str(), family.license_type.as_ref().expect("oem").as_str()],
        ["suspended", "oem"]
    );
    assert_eq!(
        [version.formats[1].format.to_string(), attempt.outcome.to_string()],
        ["parquet", "throttled"]
    );
    assert_eq!(serde_json::to_string(&family.standing).expect("serialize"), r#""suspended""#);
}

/// Every reader prints what serde puts on the wire, an `Other` included, so a
/// listing or a log line reads in the API's own words, never `Csvgz`.
#[test]
fn the_vocabulary_readers_agree_with_the_wire() {
    fn agree<T: serde::Serialize + std::fmt::Display>(variants: &[T]) {
        for variant in variants {
            let sent = serde_json::to_value(variant).expect("serialize");
            assert_eq!(Some(variant.to_string().as_str()), sent.as_str());
        }
    }
    agree(&[
        Standing::Expired,
        Standing::Licensed,
        Standing::Unlicensed,
        Standing::Other("suspended".to_owned()),
    ]);
    agree(&[
        LicenseType::Evaluation,
        LicenseType::Standard,
        LicenseType::Redistribute,
        LicenseType::Other("oem".to_owned()),
    ]);
    agree(&[DatabaseFormat::Csvgz, DatabaseFormat::Mmdb, DatabaseFormat::Other("parquet".into())]);
    agree(&[
        DownloadOutcome::Ok,
        DownloadOutcome::Unauthorized,
        DownloadOutcome::Denied,
        DownloadOutcome::Expired,
        DownloadOutcome::Unknown,
        DownloadOutcome::Unavailable,
        DownloadOutcome::Other("throttled".to_owned()),
    ]);
}

/// A value of the wrong TYPE is no value at all, so it still fails the call,
/// as the API's own fault: a retried `ServerError` carrying the 200.
#[tokio::test]
async fn a_vocabulary_member_of_the_wrong_type_still_fails_the_call() {
    let family = |standing: &str, license_type: &str, format: &str| {
        format!(
            r#"{{"databases":[{{"base":"vpn_ip","name":"VPN IP","summary":"s","starts":null,"expires":null,"renews_at":null,"notice_due_at":null,"license_type":{license_type},"in_term":true,"standing":{standing},"open":false,"versions":[{{"id":"vpn_ip_v1","version":1,"formats":[{{"format":{format},"bytes":1}}]}}]}}]}}"#
        )
    };
    for (shape, body) in [
        ("a numeric standing", family("1", "null", r#""csvgz""#)),
        ("a null standing", family("null", "null", r#""csvgz""#)),
        ("an object standing", family(r#"{"x":1}"#, "null", r#""csvgz""#)),
        ("a boolean license type", family(r#""licensed""#, "true", r#""csvgz""#)),
        ("a null format", family(r#""licensed""#, "null", "null")),
        ("a numeric format", family(r#""licensed""#, "null", "1")),
    ] {
        let stub = Stub::start([("/api/v1/database/list".to_owned(), Route::ok(body))]).await;
        let client = stub.client().retries(1).build().expect("build");

        let err = client.database().list().await.expect_err(shape);

        assert_eq!(err.kind(), ErrorKind::ServerError, "{shape}: {err}");
        assert_eq!(err.status(), Some(200), "{shape}: {err}");
        assert_eq!(stub.count(), 2, "{shape}: an unreadable answer was not retried");
    }
}

/// `Other` lets a caller NAME a format no release was built with, which the
/// API answers with a 400. It is refused before the network instead, as every
/// other SDK refuses an unpublished format.
#[tokio::test]
async fn a_format_this_release_cannot_request_is_refused_before_the_network() {
    let stub = Stub::start([]).await;
    let client = stub.client().api_key("key").build().expect("build");
    let database = client.database();
    let zip = || DatabaseFormat::Other("zip".to_owned());
    let scratch = std::env::temp_dir().join("vpndetection-other-format.zip");

    for (call, err) in [
        ("checksums", database.checksums("vpn_ip_v1", zip()).await.map(drop)),
        ("download_url", database.download_url("vpn_ip_v1", zip()).await.map(drop)),
        ("download_bytes", database.download_bytes("vpn_ip_v1", zip()).await.map(drop)),
        ("download", database.download("vpn_ip_v1", zip(), &scratch).await.map(drop)),
    ]
    .map(|(call, result)| (call, result.expect_err(call)))
    {
        assert!(matches!(err, Error::Config(_)), "{call}: {err}");
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{call}");
        assert!(err.to_string().contains(r#""zip""#), "{call}: {err}");
    }
    assert_eq!(stub.count(), 0, "a format no release publishes reached the network");
    assert!(!scratch.exists(), "a refused download left a file");
}

/// An empty `Location` names no file, and through 7.2.0 it was handed back as
/// the download link.
#[tokio::test]
async fn an_empty_location_is_a_retried_server_error() {
    let route = Route::json(302, "").header("Location", "");
    let stub = Stub::start([("/api/v1/database/download".to_owned(), route)]).await;
    let client = stub.client().api_key("key").retries(1).build().expect("build");
    let database = client.database();
    let scratch = std::env::temp_dir().join("vpndetection-empty-location.mmdb");

    let format = DatabaseFormat::Mmdb;
    for (call, answer) in [
        ("download_url", database.download_url("vpn_ip_v1", &format).await.map(drop)),
        ("download_bytes", database.download_bytes("vpn_ip_v1", &format).await.map(drop)),
        ("download", database.download("vpn_ip_v1", &format, &scratch).await.map(drop)),
    ] {
        let Err(err) = answer else { panic!("{call}: answered") };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{call}: {err}");
        assert!(err.retryable(), "{call}: {err}");
        assert_eq!(err.status(), Some(302), "{call}: {err}");
    }
    assert_eq!(stub.count(), 6, "each call sent twice");
    assert!(!scratch.exists(), "a refused download left a file");
}

/// A `Location` that is no whole `http(s)` URL is no link anyone can fetch, and
/// the error does not print it: a link's query is its signature.
#[tokio::test]
async fn a_location_that_is_no_whole_url_is_a_retried_server_error() {
    const LOCATIONS: [&str; 8] = [
        "/dl/x?sig=topsecret",
        "//host.example/x?sig=topsecret",
        "topsecret",
        "ftp://host.example/topsecret",
        "http:topsecret",
        "https:///topsecret",
        "https://?sig=topsecret",
        "file:///topsecret",
    ];
    // Each case waits out two backoffs, so they run side by side.
    let mut cases = tokio::task::JoinSet::new();
    for location in LOCATIONS {
        cases.spawn(async move {
            let route = Route::json(302, "").header("Location", location);
            let stub = Stub::start([("/api/v1/database/download".to_owned(), route)]).await;
            let client = stub.client().api_key("key").retries(2).build().expect("build");

            let got = client.database().download_url("vpn_ip_v1", DatabaseFormat::Mmdb).await;

            let Err(err) = got else { panic!("{location}: handed back {got:?}") };
            assert_eq!(err.kind(), ErrorKind::ServerError, "{location}: {err}");
            assert_eq!(err.status(), Some(302), "{location}");
            assert_eq!(stub.count(), 3, "{location}: retried like an outage");
            assert!(!format!("{err} {err:?}").contains("topsecret"), "{location}: {err}");
        });
    }
    while let Some(case) = cases.join_next().await {
        case.expect("case");
    }
}

/// A format read off an answer is handed to a download by reference, now that
/// the enum carries a value and is no longer `Copy`.
#[tokio::test]
async fn a_format_read_off_an_answer_is_taken_by_reference() {
    let stub = Stub::start([(
        "/api/v1/database/download".to_owned(),
        Route::json(302, "").header("Location", "https://s3.example/vpn_ip_v1.mmdb"),
    )])
    .await;
    let client = stub.client().api_key("key").build().expect("build");
    let formats = [DatabaseFormat::Mmdb];

    client.database().download_url("vpn_ip_v1", &formats[0]).await.expect("link");

    let request = stub.requests().remove(0);
    let target = request.header("x-stub-target").expect("the stub records every target");
    assert!(target.contains("format=mmdb"), "{target}");
}

/// A 404 from a bad dataset ID is a CLIENT error. Letting it fall through to the
/// retryable server_error default is the mistake both the Node and Go SDKs
/// shipped with.
#[tokio::test]
async fn an_unknown_dataset_is_not_retried() {
    let stub = Stub::start([(
        "/api/v1/database/metadata".to_owned(),
        Route::json(404, r#"{"rc":"NOT_FOUND"}"#),
    )])
    .await;
    let client = stub.client().api_key("key").retries(3).build().expect("build");

    let err = client.database().metadata("no_such_dataset").await.expect_err("404");

    assert_eq!(err.kind(), ErrorKind::BadRequest);
    assert!(!err.retryable());
    assert_eq!(err.message(), "NOT_FOUND");
    assert_eq!(stub.count(), 1);
}

#[test]
fn the_builder_rejects_unusable_options() {
    assert!(Client::builder().concurrency(0).build().is_err());
    assert!(Client::builder().cache(0, Duration::from_secs(60)).build().is_err());
    assert!(Client::builder().cache(10, Duration::ZERO).build().is_err());
    assert!(Client::builder().timeout(Duration::ZERO).build().is_err());
    assert!(Client::builder().base_url("not a url").build().is_err());
    assert!(Client::builder().base_url("/relative").build().is_err());
}

/// A raw `/`, `?` or `#` in a password ends the host there, so
/// `https://alice:123/456@api.vpndetection.io` names the host `alice`, and the
/// key went to it.
#[test]
fn corpus_a_base_url_whose_password_ends_the_host_early_is_refused() {
    let section = support::corpus::load().base_url_login;
    // The same mistake in the other spellings a URL parser reads.
    let also = [
        r"https://alice:123\456@api.vpndetection.io",
        "https:alice:123/456@api.vpndetection.io",
        "https:////alice:123/456@api.vpndetection.io",
        " https:\t//alice:123/456@api.vpndetection.io",
        "https://alice:123/456\n@api.vpndetection.io",
        "https://alice:123/456\u{2028}@api.vpndetection.io",
        "https://alice:123/456@api.vpndetection.io/v1/..",
        "https://alice:123/x/@localhost:8080",
        "https://alice:12/3/@gateway/v1",
        "https://alice:12//@localhost",
        "https://proxy.example.test/v1/@edge",
    ];
    for url in section.refused.iter().map(String::as_str).chain(also) {
        let err = Client::builder().base_url(url).api_key("secret-key").build().expect_err(url);

        assert_eq!(err.kind(), ErrorKind::BadRequest, "{url}: {}", section.why);
        let said = format!("{err} {err:?}");
        assert!(said.contains("%40"), "{url}: {said}");
        for part in ["alice", "123", "456", "vpndetection.io", "localhost", "gateway", "/v1"] {
            assert!(!said.contains(part), "{url} is quoted back: {said}");
        }
        let printed = format!("{:?}", Client::builder().base_url(url));
        assert!(!printed.contains("456"), "{url} is printed: {printed}");
        let options = vpndetection::middleware::Options::new().base_url(url).api_key("secret-key");
        assert!(vpndetection::middleware::Core::new(options).is_err(), "{url}");
    }
    // A login that is percent-encoded leaves the host where it was written, and
    // the last `@` before the path ends it.
    let kept = [
        "https://alice:123%2F456@api.vpndetection.io",
        "https://alice@example.com:pw@proxy.example.test/v1",
    ];
    for url in section.accepted.iter().map(String::as_str).chain(kept) {
        Client::builder().base_url(url).api_key("secret-key").build().expect(url);
    }
}

#[tokio::test]
async fn an_ipv6_address_survives_the_path_template() {
    let stub = Stub::start([(
        "/2606:4700:4700::1111".to_owned(),
        Route::ok(r#"{"ip":"2606:4700:4700::1111","is_vpn":false}"#),
    )])
    .await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("2606:4700:4700::1111").await.expect("lookup");

    assert_eq!(result.ip, "2606:4700:4700::1111");
}

/// A key of blanks went out as a bare `Bearer`, which reads as a wrong key
/// rather than none, and a padded key went out padded (5.9.0); the blanks
/// around a key, a file's newline among them, are no part of it.
#[tokio::test]
async fn a_key_is_trimmed_and_a_blank_one_is_no_key() {
    let stub = Stub::start(Stub::ok_routes(&["9.9.9.9"])).await;

    for key in ["   ", "\t", " \r\n "] {
        let client = stub.client().api_key(key).no_cache().build().expect("build");
        client.lookup("9.9.9.9").await.expect("lookup");
    }
    let client = stub.client().api_key(" key\r\n").build().expect("build");
    client.lookup("9.9.9.9").await.expect("lookup");

    let calls = stub.requests();
    assert_eq!(calls.len(), 4);
    for call in &calls[..3] {
        assert_eq!(call.header("authorization"), None);
    }
    assert_eq!(calls[3].header("authorization"), Some("Bearer key"));
}

/// A key holding a character past ASCII goes out as its UTF-8 bytes. Built as a
/// `String` header value it failed every call as a retried `network` error with
/// nothing sent, through 7.1.4.
#[tokio::test]
async fn a_key_holding_characters_past_ascii_is_sent_as_utf8() {
    let list = "/api/v1/database/list".to_owned();
    let stub = Stub::start([(list, Route::ok(r#"{"databases":[]}"#))]).await;
    let keys = ["sk-t\u{e9}st", "sk-\u{4e2d}\u{6587}", "sk\u{2028}test"];

    for key in keys {
        let client = stub.client().api_key(key).retries(0).build().expect(key);
        client.database().list().await.expect(key);
    }

    let calls = stub.requests();
    assert_eq!(calls.len(), keys.len());
    for (call, key) in calls.iter().zip(keys) {
        assert_eq!(call.header("authorization"), Some(format!("Bearer {key}").as_str()));
    }
}

/// A crate built with no TLS feature connects to no https URL of its own, so the
/// failure names the two features, and still keeps a download link's query out.
/// Run with `cargo test --no-default-features`.
#[cfg(not(any(feature = "rustls-tls", feature = "native-tls")))]
#[tokio::test]
async fn a_build_without_tls_says_so_when_an_https_request_fails() {
    let client =
        Client::builder().base_url("https://127.0.0.1:1").retries(0).build().expect("build");

    let err = client.lookup("9.9.9.9").await.expect_err("no https without TLS");

    assert_eq!(err.kind(), ErrorKind::Network, "{err}");
    for named in ["without a TLS feature", "rustls-tls", "native-tls"] {
        assert!(err.to_string().contains(named), "{err}");
        assert!(err.message().contains(named), "{err}");
    }
    assert!(!format!("{err} {err:?}").contains("9.9.9.9"), "the path reached the error: {err:?}");

    let stub = Stub::start([]).await;
    let location = "https://127.0.0.1:1/files/x.csv.gz?X-Amz-Signature=secretsignature";
    let download = "/api/v1/database/download";
    stub.route(download, Route::json(302, "").header("Location", location));
    let client = stub.client().retries(0).build().expect("build");
    let err = client
        .database()
        .download_bytes("cdn_ip_v1", DatabaseFormat::Csvgz)
        .await
        .expect_err("no https without TLS");
    assert!(err.to_string().contains("without a TLS feature"), "{err}");
    assert!(!format!("{err} {err:?}").contains("secretsignature"), "{err:?}");
}

/// `is_vpn` and the AS's `type` may be left out and are never null, so a null
/// is an answer the call cannot read, a retried `server_error`, and in a batch
/// that entry's. Through 7.1.4 each read as left out.
#[tokio::test]
async fn a_null_is_vpn_or_as_type_is_an_answer_the_client_cannot_read() {
    let asn = r#"{"asn":9009,"name":"M247","domain":"m247.com","type":null,"prefix":"9.9.9.0/24","country":"RO","rpki_status":"valid"}"#;
    let cases = [
        ("9.9.9.9", r#"{"ip":"9.9.9.9","is_vpn":null}"#.to_owned()),
        ("8.8.4.4", format!(r#"{{"ip":"8.8.4.4","is_vpn":true,"asn":{asn}}}"#)),
    ];
    for (ip, body) in &cases {
        let stub = Stub::start([(format!("/{ip}"), Route::ok(body.clone()))]).await;
        let client = stub.client().no_cache().retries(1).build().expect("build");

        let err = client.lookup(ip).await.expect_err(body);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{body}: {err}");
        assert!(err.retryable(), "{body}: {err}");
        assert_eq!(stub.count(), 2, "{body}: retried like any unreadable answer");

        let mut batch = client.lookup_batch([*ip], BatchOptions::new()).await;
        let err = batch.swap_remove(*ip).expect("answered").expect_err(body);
        assert_eq!(err.kind(), ErrorKind::ServerError, "batch, {body}: {err}");
    }

    // Left out, each still reads `None`.
    let body = r#"{"ip":"9.9.9.9","asn":{"asn":0,"name":"","domain":"","prefix":"","country":"","rpki_status":""}}"#;
    let stub = Stub::start([("/9.9.9.9".to_owned(), Route::ok(body))]).await;
    let found = stub.client().build().expect("build").lookup("9.9.9.9").await.expect(body);
    assert_eq!(found.is_vpn, None);
    assert_eq!(found.asn.as_ref().and_then(|asn| asn.r#type.as_deref()), None);
}

/// A builder or a client printed into a log shows no key: through 7.1.4 both
/// printed it whole.
#[test]
fn a_printed_builder_or_client_never_shows_the_key() {
    let builder = Client::builder().api_key("secret-key-never-printed");
    let printed = format!("{builder:?} {builder:#?}");
    let client = builder.build().expect("build");
    let printed = format!("{printed} {client:?} {client:#?} {:?}", client.database());
    assert!(!printed.contains("secret-key-never-printed"), "{printed}");
    assert!(printed.contains("redacted"), "{printed}");
}

/// Through 7.2.0 it printed every cached answer, so a server logging its client
/// wrote its visitors' addresses into the line.
#[tokio::test]
async fn a_printed_client_lists_no_looked_up_address() {
    let stub = Stub::start(Stub::ok_routes(&["45.83.91.1"])).await;
    let client = stub.client().api_key("secret-key-never-printed").build().expect("build");
    client.lookup("45.83.91.1").await.expect("lookup");

    let printed = format!("{client:?} {client:#?} {:?} {:?}", client.database(), client.oauth());

    assert!(!printed.contains("45.83.91.1"), "{printed}");
    assert!(!printed.contains("secret-key-never-printed"), "{printed}");
}

/// reqwest failed every call with such a key as a retried `network` error with
/// nothing sent (5.9.0), and a tab went out on the wire.
#[test]
fn a_key_holding_a_control_character_is_refused_at_build() {
    for key in
        ["sk\u{1}test", "sk-test\u{7f}", "sk\ttest", "sk\u{85}test", "sk-test\r\nX-Injected: 1"]
    {
        let err = Client::builder().api_key(key).build().expect_err(key);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{key:?}");
        assert!(err.to_string().contains("control character"), "{err}");
        assert!(!err.to_string().contains("sk"), "the key reached the message: {err}");
    }
}

/// An empty `error` beside an `rc` read as the empty message, so the error
/// said only its status (5.9.0).
#[tokio::test]
async fn an_empty_error_message_gives_way_to_the_rc() {
    let stub = Stub::start([(
        "/9.9.9.9".to_owned(),
        Route::json(429, r#"{"error":"","rc":"QUOTA_EXCEEDED"}"#),
    )])
    .await;
    let client = stub.client().api_key("key").build().expect("build");

    let err = client.lookup("9.9.9.9").await.expect_err("a spent quota");

    assert_eq!(err.kind(), ErrorKind::QuotaExceeded);
    assert!(err.to_string().contains("QUOTA_EXCEEDED"), "{err}");
}

const ENTITLEMENT_BODY: &str = r#"{
  "org_id": "85bb51e4-2eb6-4a31-8e4d-02ba8b98fe61",
  "apikey": {
    "id": "0ab424cc-7619-4dad-b027-afacdc2cedb0",
    "expires": null,
    "allowed_cidrs": []
  },
  "plan": {"key": "max", "name": "Max", "tier": "max"},
  "usage": {
    "requests": 580,
    "quota": 5000000,
    "hard_limit": null,
    "window_start": "2026-09-04T07:00:00Z",
    "window_end": "2026-10-04T07:00:00Z"
  }
}"#;

#[tokio::test]
async fn my_ip_classifies_the_calling_address() {
    let stub =
        Stub::start([("/myip".to_string(), Route::ok(r#"{"ip":"45.83.91.1","is_vpn":true}"#))])
            .await;
    let client = stub.client().build().expect("build");

    let answer = client.my_ip().await.expect("my_ip");

    assert_eq!(answer.ip, "45.83.91.1");
    assert_eq!(answer.is_vpn, Some(true));
}

/// The cache is keyed by address, and which address this is IS the question.
#[tokio::test]
async fn my_ip_is_not_cached() {
    let stub =
        Stub::start([("/myip".to_string(), Route::ok(r#"{"ip":"45.83.91.1","is_vpn":true}"#))])
            .await;
    let client = stub.client().build().expect("build");

    client.my_ip().await.expect("my_ip");
    client.my_ip().await.expect("my_ip");

    assert_eq!(stub.count(), 2);
}

#[tokio::test]
async fn my_entitlement_reports_the_plan_and_the_usage() {
    let stub =
        Stub::start([("/api/v1/entitlement".to_string(), Route::ok(ENTITLEMENT_BODY))]).await;
    let client = stub.client().build().expect("build");

    let ent = client.my_entitlement().await.expect("my_entitlement");

    assert_eq!(ent.plan.key, "max");
    assert_eq!(ent.plan.name, "Max");
    assert_eq!(ent.plan.tier, "max");
    assert_eq!(ent.usage.requests, 580);
    assert_eq!(ent.usage.quota, 5_000_000);
    // None means NEVER stop, which is not the same as a limit of zero.
    assert_eq!(ent.usage.hard_limit, None);
    assert!(ent.apikey.allowed_cidrs.is_empty());
    assert_eq!(ent.apikey.expires, None);
}

/// The whole point is what has been spent.
#[tokio::test]
async fn my_entitlement_is_not_cached() {
    let stub =
        Stub::start([("/api/v1/entitlement".to_string(), Route::ok(ENTITLEMENT_BODY))]).await;
    let client = stub.client().build().expect("build");

    client.my_entitlement().await.expect("my_entitlement");
    client.my_entitlement().await.expect("my_entitlement");

    assert_eq!(stub.count(), 2);
}

#[tokio::test]
async fn my_entitlement_surfaces_an_unauthorized_key() {
    let stub = Stub::start([(
        "/api/v1/entitlement".to_string(),
        Route::json(401, r#"{"error":"invalid API key"}"#),
    )])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let err = client.my_entitlement().await.expect_err("expected an error");
    assert_eq!(err.kind(), ErrorKind::Unauthorized);
}

/// Awaits a call that must fail, and how long it took to.
async fn stalled<T: std::fmt::Debug>(
    call: impl Future<Output = Result<T, Error>>,
) -> (Error, Duration) {
    let start = Instant::now();
    let err = call.await.expect_err("a stalled origin cannot have answered");
    (err, start.elapsed())
}

/// A timeout is the crate's own retryable transport error, and says it timed out.
fn assert_timed_out(call: &str, err: &Error) {
    assert_eq!(err.kind(), ErrorKind::Network, "{call}: {err}");
    assert!(err.retryable(), "{call}: a timeout is worth another attempt");
    assert!(err.message().contains("timed out"), "{call}: {}", err.message());
}

fn served(ip: &str) -> (String, Route) {
    (format!("/{ip}"), Route::ok(format!(r#"{{"ip":"{ip}","is_vpn":false}}"#)))
}

/// A middleware looks the visitor up on every request a page fires, all at once,
/// so concurrent misses for one address must share one request.
#[tokio::test]
async fn concurrent_misses_for_one_address_share_one_request() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], Duration::from_millis(200)).await;
    let client = stub.client().build().expect("build");

    let answers =
        futures_util::future::join_all((0..20).map(|_| client.lookup("45.83.91.1"))).await;

    assert_eq!(stub.count(), 1, "20 concurrent callers sent {} requests", stub.count());
    for answer in answers {
        assert_eq!(answer.expect("every caller is answered").ip, "45.83.91.1");
    }
}

/// A failure is handed to every caller waiting on it and cached for none, so the
/// next call asks again.
#[tokio::test]
async fn a_shared_failure_reaches_every_waiter_and_is_not_cached() {
    let stub = Stub::start_with_delay([], Duration::from_millis(200)).await;
    stub.sequence(
        "/45.83.91.1",
        [
            Route::json(403, r#"{"error":"forbidden"}"#),
            Route::ok(r#"{"ip":"45.83.91.1","is_vpn":true}"#),
        ],
    );
    let client = stub.client().build().expect("build");

    let answers = futures_util::future::join_all((0..5).map(|_| client.lookup("45.83.91.1"))).await;

    assert_eq!(stub.count(), 1);
    for answer in answers {
        assert_eq!(answer.expect_err("the one request failed").kind(), ErrorKind::Forbidden);
    }
    assert_eq!(client.lookup("45.83.91.1").await.expect("asked again").is_vpn, Some(true));
    assert_eq!(stub.count(), 2, "the failure was cached");
}

/// A batch awaits the lookup already in flight for one of its addresses rather
/// than sending that address again.
#[tokio::test]
async fn a_batch_awaits_a_lookup_in_flight() {
    let stub = Stub::start_with_delay([served("45.83.91.1"), served("45.83.91.2")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (single, batch) = tokio::join!(client.lookup("45.83.91.1"), async {
        tokio::time::sleep(STAGGER / 4).await;
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()).await
    });

    single.expect("the lookup");
    assert!(batch.values().all(Result::is_ok), "{batch:?}");
    let calls = stub.requests();
    assert_eq!(calls.len(), 2, "{:?}", stub.calls());
    let posted = calls.iter().find(|call| call.path == "/batch").expect("the batch was sent");
    assert!(!posted.body.contains("45.83.91.1"), "the batch sent it again: {}", posted.body);
}

/// A lookup awaits the batch in flight that carries its address.
#[tokio::test]
async fn a_lookup_awaits_a_batch_in_flight() {
    let stub = Stub::start_with_delay([served("45.83.91.1"), served("45.83.91.2")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (batch, single) = tokio::join!(
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()),
        async {
            tokio::time::sleep(STAGGER / 4).await;
            client.lookup("45.83.91.2").await
        }
    );

    assert!(batch.values().all(Result::is_ok), "{batch:?}");
    assert_eq!(single.expect("the lookup").ip, "45.83.91.2");
    assert_eq!(stub.calls(), ["/batch"]);
}

/// A lookup that joined a batch takes the batch's answer for its address, a
/// failed one included, which the cache never holds for it to fall back on.
#[tokio::test]
async fn a_lookup_takes_the_failure_of_the_batch_it_joined() {
    let refused = ("/45.83.91.2".to_owned(), Route::json(403, r#"{"error":"forbidden"}"#));
    let stub = Stub::start_with_delay([served("45.83.91.1"), refused], STAGGER).await;
    let client = stub.client().build().expect("build");

    let (_, single) = tokio::join!(
        client.lookup_batch(["45.83.91.1", "45.83.91.2"], BatchOptions::new()),
        async {
            tokio::time::sleep(STAGGER / 4).await;
            client.lookup("45.83.91.2").await
        }
    );

    assert_eq!(single.expect_err("the batch's failure").kind(), ErrorKind::Forbidden);
    assert_eq!(stub.calls(), ["/batch"]);
}

/// Dropping the caller that leads a request must not fail the others waiting on
/// it: one of them asks again.
#[tokio::test]
async fn a_waiter_outlives_the_caller_it_joined() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], STAGGER).await;
    let client = stub.client().build().expect("build");

    let leader = tokio::time::timeout(STAGGER / 2, client.lookup("45.83.91.1"));
    let waiter = async {
        tokio::time::sleep(STAGGER / 4).await;
        client.lookup("45.83.91.1").await
    };
    let (dropped, answer) = tokio::join!(leader, waiter);

    assert!(dropped.is_err(), "the leader should have been cut off");
    assert_eq!(answer.expect("the waiter asked again").ip, "45.83.91.1");
    assert_eq!(stub.count(), 2);
}

/// Without a cache every lookup is served, as `no_cache` promises.
#[tokio::test]
async fn a_client_without_a_cache_shares_nothing() {
    let stub = Stub::start_with_delay([served("45.83.91.1")], Duration::from_millis(100)).await;
    let client = stub.client().no_cache().build().expect("build");

    futures_util::future::join_all((0..3).map(|_| client.lookup("45.83.91.1"))).await;
    let batch = || client.lookup_batch(["45.83.91.1"], BatchOptions::new());
    tokio::join!(batch(), batch());

    assert_eq!(stub.calls(), ["/45.83.91.1", "/45.83.91.1", "/45.83.91.1", "/batch", "/batch"]);
}

/// Long enough that a call started a quarter of it later is still concurrent.
const STAGGER: Duration = Duration::from_millis(400);

/// No attempt can meet a zero timeout, so it is refused where it is set, before a
/// bogon or a cache hit can answer without a request to fail.
#[tokio::test]
async fn a_zero_per_call_timeout_is_refused_before_anything_answers() {
    let stub = Stub::start([served("45.83.91.1")]).await;
    let client = stub.client().build().expect("build");
    client.lookup("45.83.91.1").await.expect("warm the cache");
    let zero = || LookupOptions::new().timeout(Duration::ZERO);

    for (call, answer) in [
        ("a served address", client.lookup_with("45.83.91.2", zero()).await.map(|_| ())),
        ("a bogon", client.lookup_with("10.0.0.1", zero()).await.map(|_| ())),
        ("a cache hit", client.lookup_with("45.83.91.1", zero()).await.map(|_| ())),
        ("my_ip", client.my_ip_with(zero()).await.map(|_| ())),
        ("my_entitlement", client.my_entitlement_with(zero()).await.map(|_| ())),
    ] {
        let err = answer.expect_err(call);
        assert_eq!(err.kind(), ErrorKind::BadRequest, "{call}: {err}");
    }
    let batch = client
        .lookup_batch(["10.0.0.1", "45.83.91.1"], BatchOptions::new().timeout(Duration::ZERO))
        .await;
    for (ip, answer) in batch {
        assert_eq!(answer.expect_err(&ip).kind(), ErrorKind::BadRequest, "{ip}");
    }
    assert_eq!(stub.count(), 1, "a refused call still sent a request");
}

/// Past 2^31 - 1 ms a `Retry-After` is waited out on the client's own backoff,
/// still a throttle, from the API and from object storage alike.
#[tokio::test]
async fn a_retry_after_past_its_bound_waits_the_backoff() {
    for value in ["2147484", "9223372036854775807", "Fri, 31 Dec 9999 23:59:59 GMT"] {
        let stub = Stub::start([]).await;
        stub.sequence(
            "/45.83.91.1",
            [
                Route::json(429, r#"{"error":"slow down"}"#).header("Retry-After", value),
                Route::ok(r#"{"ip":"45.83.91.1","is_vpn":false}"#),
            ],
        );
        let client = stub.client().build().expect("build");
        let answer = tokio::time::timeout(Duration::from_secs(5), client.lookup("45.83.91.1"))
            .await
            .unwrap_or_else(|_| panic!("Retry-After {value} held the call"));
        assert_eq!(answer.expect("retried").ip, "45.83.91.1", "Retry-After {value}");

        let stub = Stub::start([]).await;
        let object = format!("{}/object", stub.base_url);
        stub.route("/api/v1/database/download", Route::json(302, "").header("Location", &object));
        stub.sequence(
            "/object",
            [Route::json(429, "").header("Retry-After", value), Route::ok("abcd")],
        );
        let client = stub.client().build().expect("build");
        let database = client.database();
        let download = database.download_bytes("vpn_ip", DatabaseFormat::Csvgz);
        let bytes = tokio::time::timeout(Duration::from_secs(5), download)
            .await
            .unwrap_or_else(|_| panic!("Retry-After {value} held the transfer"));
        assert_eq!(bytes.expect("retried").len(), 4, "Retry-After {value}");
    }

    // One below the bound is still the server's to set.
    let stub = Stub::start([]).await;
    stub.sequence(
        "/45.83.91.1",
        [Route::json(429, r#"{"error":"slow down"}"#).header("Retry-After", "2147483")],
    );
    let client = stub.client().build().expect("build");
    let held = tokio::time::timeout(Duration::from_secs(2), client.lookup("45.83.91.1")).await;
    assert!(held.is_err(), "Retry-After 2147483 was not waited out");
}

#[tokio::test]
async fn a_served_is_bogon_reaches_the_result() {
    let routes = vec![
        ("/8.8.8.8".to_owned(), Route::ok(r#"{"ip":"8.8.8.8","is_bogon":true,"is_vpn":false}"#)),
        ("/8.8.4.4".to_owned(), Route::ok(r#"{"ip":"8.8.4.4","is_bogon":false,"is_vpn":false}"#)),
    ];
    let stub = Stub::start(routes).await;
    let client = stub.client().no_cache().build().expect("build");

    let single = client.lookup("8.8.8.8").await.expect("lookup");
    assert!(single.is_bogon, "lookup: is_bogon is false, want the served true");
    let batch = client.lookup_batch(["8.8.8.8", "8.8.4.4"], BatchOptions::new()).await;
    assert!(batch["8.8.8.8"].as_ref().expect("8.8.8.8").is_bogon, "batch: want the served true");
    assert!(!batch["8.8.4.4"].as_ref().expect("8.8.4.4").is_bogon, "batch: want the served false");
}

/// No member of a lookup answer may be null, at any depth, so a null inside a
/// detail object is an answer the call cannot read, a retried `server_error`,
/// and in a batch that entry's. Through 7.3.0 each read as left out.
#[tokio::test]
async fn a_null_inside_a_detail_object_is_an_answer_the_client_cannot_read() {
    let location = json!({
        "continent": "", "continent_name": "", "country": "", "country_name": "", "timezone": "",
        "currency_code": "", "currency_name": "", "currency_symbol": "", "flag_emoji": "",
        "flag_unicode": "",
    });
    let asn = json!({
        "asn": 0, "name": "", "domain": "", "prefix": "", "country": "", "rpki_status": "",
    });
    let company = json!({ "name": "", "domain": "" });
    let abuse = json!({ "email": "" });
    // Each detail object with the members it requires, then those it may leave out.
    let details: [(&str, &serde_json::Value, &[&str]); 16] = [
        ("vpn", &json!({}), &["provider", "provider_name", "last_seen", "confidence"]),
        ("hosting", &json!({}), &["provider", "provider_name", "confidence", "last_seen"]),
        (
            "bot",
            &json!({}),
            &[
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
        ),
        (
            "resproxy",
            &json!({}),
            &[
                "provider",
                "provider_name",
                "first_seen",
                "last_seen",
                "hits",
                "hits_days_pct",
                "providers_num",
            ],
        ),
        (
            "ispproxy",
            &json!({}),
            &["provider", "provider_name", "first_seen", "last_seen", "confidence"],
        ),
        (
            "pubproxy",
            &json!({}),
            &["entry", "exit", "protocols", "num_ports", "num_proxies", "last_seen", "last_usable"],
        ),
        ("carrier", &json!({}), &["name", "mcc", "mnc", "country", "confidence"]),
        (
            "satellite",
            &json!({}),
            &["provider", "provider_name", "orbit", "segment", "country", "asn", "confidence"],
        ),
        (
            "ssh",
            &json!({}),
            &["port", "banner", "host_key_fp", "session_ok", "first_seen", "last_seen"],
        ),
        ("smtp", &json!({}), &["port", "banner", "session_ok", "first_seen", "last_seen"]),
        (
            "dns_resolver",
            &json!({}),
            &["port", "recursion_available", "rcode", "answer_correct", "first_seen", "last_seen"],
        ),
        (
            "bittorrent",
            &json!({}),
            &[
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
        ),
        (
            "location",
            &location,
            &[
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
        ("asn", &asn, &["type"]),
        ("company", &company, &["type", "country"]),
        (
            "abuse",
            &abuse,
            &["name", "phone", "address", "country", "network", "validated", "unvalidated_since"],
        ),
    ];

    let answer = |ip: &str, object: &str, value: &serde_json::Value| {
        let mut body = json!({ "ip": ip });
        body[object] = value.clone();
        body.to_string()
    };
    let mut cases = vec![
        r#"{"ip":"8.8.8.8","is_vpn":true,"vpn":{"provider":null}}"#.to_owned(),
        r#"{"ip":"8.8.8.8","location":{"city":null}}"#.to_owned(),
    ];
    let mut controls = Vec::new();
    for (object, required, optional) in details {
        controls.push(answer("8.8.8.8", object, required));
        for member in optional {
            let mut value = required.clone();
            value[*member] = serde_json::Value::Null;
            cases.push(answer("8.8.8.8", object, &value));
        }
    }

    for body in &controls {
        let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(body.clone()))]).await;
        stub.client().retries(0).build().expect("build").lookup("8.8.8.8").await.expect(body);
    }

    let mut answered = Vec::new();
    for body in &cases {
        let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(body.clone()))]).await;
        let client = stub.client().no_cache().retries(1).build().expect("build");

        let Err(err) = client.lookup("8.8.8.8").await else {
            answered.push(body);
            continue;
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{body}: {err}");
        assert!(err.retryable(), "{body}: {err}");
        assert_eq!(err.status(), Some(200), "{body}: {err}");
        assert_eq!(stub.count(), 2, "{body}: retried like any unreadable answer");

        let mut batch = client.lookup_batch(["8.8.8.8"], BatchOptions::new()).await;
        let err = batch.swap_remove("8.8.8.8").expect("answered").expect_err(body);
        assert_eq!(err.kind(), ErrorKind::ServerError, "batch, {body}: {err}");
    }
    assert!(answered.is_empty(), "{} of {} answered: {answered:#?}", answered.len(), cases.len());
}

/// A member of a database answer may be left out and is never `null`, so one
/// that is `null` is an answer the client cannot read. Through 7.3.1 it read as
/// left out.
#[tokio::test]
async fn a_null_in_a_database_answer_is_a_retried_server_error() {
    const METADATA: &str = "/api/v1/database/metadata";
    const LIST: &str = "/api/v1/database/list";
    let meta = |member: &str| {
        format!(r#"{{"id":"vpn_ip_v1","updated":"2026-10-20","entries":1,"schema":{{}},{member}}}"#)
    };
    let version =
        |member: &str| format!(r#"{{"id":"vpn_ip_v1","version":1,"formats":[],{member}}}"#);
    let listed = |member: &str| {
        family("2026-10-20T00:00:00Z")
            .replace(r#""versions":[]"#, &format!(r#""versions":[{}]"#, version(member)))
    };
    let column = r#""schema":{"csvgz":[{"name":"ip","type":"string","description":null}]}"#;
    let cases = [
        (METADATA, meta(r#""update_freq":null"#)),
        (METADATA, meta(r#""size":null"#)),
        (METADATA, meta(r#""sample":null"#)),
        (METADATA, meta(r#""sample_size":null"#)),
        (METADATA, meta(r#""sample_entries":null"#)),
        (METADATA, meta("\"entries\":1").replace(r#""schema":{},"entries":1"#, column)),
        (LIST, listed(r#""summary":null"#)),
        (LIST, listed(r#""sample_formats":null"#)),
    ];
    let mut answered = Vec::new();
    for (path, body) in cases {
        let stub = Stub::start([(path.to_owned(), Route::ok(body.clone()))]).await;
        let client = stub.client().api_key("key").retries(1).build().expect("build");
        let failed = match path {
            METADATA => client.database().metadata("vpn_ip_v1").await.err(),
            _ => client.database().list().await.err(),
        };
        let Some(err) = failed else {
            answered.push(body);
            continue;
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{body}: {err}");
        assert_eq!(err.status(), Some(200), "{body}: {err}");
        assert_eq!(stub.count(), 2, "{body}: retried like any unreadable answer");
    }
    assert!(answered.is_empty(), "read as left out: {answered:#?}");

    // Left out, each still reads.
    let stub = Stub::start([
        (
            METADATA.to_owned(),
            Route::ok(
                r#"{"id":"vpn_ip_v1","updated":"2026-10-20","entries":1,"schema":{"csvgz":[{"name":"ip","type":"string"}]}}"#,
            ),
        ),
        (LIST.to_owned(), Route::ok(listed(r#""summary":"s""#))),
    ])
    .await;
    let client = stub.client().api_key("key").build().expect("build");
    assert!(client.database().metadata("vpn_ip_v1").await.expect("metadata").sample.is_none());
    assert!(client.database().list().await.expect("list")[0].versions[0].sample_formats.is_none());
}

/// A batch sends what it is given, and an entry the answer leaves out or garbles
/// is named by its key alone: the text may be a visitor's.
#[tokio::test]
async fn a_batch_entrys_error_does_not_repeat_the_text_asked_about() {
    let stub = Stub::start([]).await;
    let text = "x\nforged log line";
    let body = json!({ "results": { "y forged": 1 }, "errors": { "z forged": 1 } }).to_string();
    stub.sequence("/batch", [Route::ok(body)]);
    let client = stub.client().retries(0).build().expect("build");

    let answers = client.lookup_batch([text, "y forged", "z forged"], BatchOptions::new()).await;

    assert_eq!(answers.len(), 3);
    for (key, answer) in answers {
        let err = answer.expect_err(&key);
        assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
        assert!(!err.to_string().contains("forged"), "{err}");
    }
}

/// A user and password written into the base URL are sent, and reach nothing the
/// crate prints or a link for a visitor's browser.
#[tokio::test]
async fn a_login_in_the_base_url_is_never_printed() {
    let body = r#"{"ip":"8.8.8.8","is_vpn":false}"#;
    let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(body))]).await;
    let base = stub.base_url.replace("//", "//someone:hunter2@");
    let builder = Client::builder().base_url(&base);
    let mut printed = vec![format!("{builder:?}")];
    let client = builder.build().expect("build");

    client.lookup("8.8.8.8").await.expect("lookup");
    let sent = stub.requests();
    assert!(
        sent[0].headers.iter().any(|(_, value)| value == "Basic c29tZW9uZTpodW50ZXIy"),
        "the login is still sent: {:?}",
        sent[0].headers
    );

    let url = client
        .oauth()
        .authorization_url("id", "https://a.example/callback", "challenge")
        .expect("url");
    assert!(url.starts_with(&format!("{}/oauth/authorize?", stub.base_url)), "{url}");
    printed.extend([
        url,
        format!("{client:?}"),
        format!("{:?}", client.oauth()),
        format!("{:?}", client.database()),
    ]);
    // One the builder refuses is not quoted back, parsed or not.
    for bad in [
        "https://someone:hunter2@exa mple",
        "https://someone:hunter2@host:99999",
        "someone:hunter2@api.example.com",
    ] {
        let builder = Client::builder().base_url(bad);
        printed.push(format!("{builder:?}"));
        let err = builder.build().expect_err(bad);
        printed.extend([err.to_string(), format!("{err:?}")]);
    }
    for text in printed {
        assert!(!text.contains("hunter2") && !text.contains("someone"), "{text}");
    }

    // A page served as a 200 on the download link is still an outage, not a
    // redirect the client followed.
    stub.route("/api/v1/database/download", Route::ok("<html>"));
    let plain = Client::builder().base_url(&base).retries(0).build().expect("build");
    let outcome = plain.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;
    let err = outcome.expect_err("a page");
    assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
}

/// A request carries one `Authorization` header, and with a key it is the key's:
/// the login in the base URL is left off, never sent in the key's place or
/// beside it. Without a key the login goes as Basic.
#[tokio::test]
async fn the_key_goes_rather_than_a_login_in_the_base_url() {
    let stub = Stub::start([
        ("/8.8.8.8".to_owned(), Route::ok(r#"{"ip":"8.8.8.8","is_vpn":false}"#)),
        ("/api/v1/database/list".to_owned(), Route::ok(r#"{"databases":[]}"#)),
        (
            "/api/v1/database/download".to_owned(),
            Route::json(302, "").header("location", "https://a.example/file"),
        ),
    ])
    .await;

    for (login, key, header) in [
        ("someone:hunter2", Some("key"), "Bearer key"),
        ("token", Some("key"), "Bearer key"),
        ("%E9:pw", Some("key"), "Bearer key"),
        ("someone:hunter2", None, "Basic c29tZW9uZTpodW50ZXIy"),
        ("token", None, "Basic dG9rZW46"),
    ] {
        let base = stub.base_url.replace("//", &format!("//{login}@"));
        let builder = stub.client().base_url(base);
        let client = match key {
            Some(key) => builder.api_key(key).build().expect("build"),
            None => builder.build().expect("build"),
        };
        let before = stub.count();
        client.lookup("8.8.8.8").await.expect("lookup");
        client.lookup_batch(["8.8.4.4"], BatchOptions::new()).await;
        client.database().list().await.expect("list");
        client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await.expect("link");

        let calls = stub.requests().split_off(before);
        assert_eq!(calls.len(), 4, "{login}");
        for call in calls {
            let sent: Vec<&str> = call
                .headers
                .iter()
                .filter(|(name, _)| name == "authorization")
                .map(|(_, value)| value.as_str())
                .collect();
            assert_eq!(sent, [header], "{login}: {} {}", call.method, call.path);
        }
    }
}

/// reqwest leaves a login it cannot decode in the URL, so a page on the download
/// link is compared without it either way.
#[tokio::test]
async fn a_page_on_the_download_link_is_an_outage_with_a_login_that_cannot_be_decoded() {
    let page = ("/api/v1/database/download".to_owned(), Route::ok("<html>"));
    let stub = Stub::start([page]).await;
    let base = stub.base_url.replace("//", "//%E9:pw@");
    let client = stub.client().base_url(base).api_key("key").retries(0).build().expect("build");

    let outcome = client.database().download_url("bogon_ip_v1", DatabaseFormat::Csvgz).await;

    let err = outcome.expect_err("a page");
    assert_eq!(err.kind(), ErrorKind::ServerError, "{err}");
}

/// Serde also reads a struct from an array, so an empty array in a lookup
/// could look like the empty object served when a flag is false.
#[tokio::test]
async fn a_lookup_detail_served_as_an_array_is_a_retried_server_error() {
    let mut cases = Vec::new();
    for member in [
        "vpn",
        "hosting",
        "relay",
        "tor",
        "cdn",
        "bot",
        "resproxy",
        "dcproxy",
        "mobproxy",
        "ispproxy",
        "pubproxy",
        "carrier",
        "satellite",
        "ssh",
        "smtp",
        "dns_resolver",
        "bittorrent",
    ] {
        cases.push((member, json!({}), json!([])));
    }
    cases.push((
        "asn",
        json!({"asn":9009,"name":"M247","domain":"example.com","type":"hosting",
            "prefix":"146.70.116.0/24","country":"RO","rpki_status":"valid"}),
        json!([9009, "M247", "example.com", "hosting", "146.70.116.0/24", "RO", "valid"]),
    ));
    cases.push((
        "web",
        json!([{"port":80,"tls_ok":false,"session_ok":true,"status_code":200,
            "server":"","location":"","title":"","cert_subject_cn":"","cert_subject_o":"",
            "cert_issuer_dn":"","cert_browser_trusted":false,"tls_version":"",
            "first_seen":"2026-01-01","last_seen":"2026-01-02"}]),
        json!([[
            80,
            false,
            true,
            200,
            "",
            "",
            "",
            "",
            "",
            "",
            false,
            "",
            "2026-01-01",
            "2026-01-02"
        ]]),
    ));

    let mut accepted = Vec::new();
    for (member, object, array) in cases {
        let answer = |detail| json!({"ip":"8.8.8.8", (member):detail}).to_string();
        let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(answer(object)))]).await;
        stub.client().retries(0).build().expect("build").lookup("8.8.8.8").await.expect(member);

        let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(answer(array)))]).await;
        let client = stub.client().no_cache().retries(1).build().expect("build");
        let Err(err) = client.lookup("8.8.8.8").await else {
            accepted.push(member);
            continue;
        };
        assert_eq!(err.kind(), ErrorKind::ServerError, "{member}: {err}");
        assert_eq!(err.status(), Some(200), "{member}: {err}");
        assert_eq!(stub.count(), 2, "{member}: an unreadable answer was not retried");
    }
    assert!(accepted.is_empty(), "arrays read as objects in {accepted:?}");
}

#[tokio::test]
async fn an_array_cannot_stand_in_for_an_answer_or_one_of_its_objects() {
    const LIST: &str = "/api/v1/database/list";
    const CHECKSUM: &str = "/api/v1/database/checksum";
    const METADATA: &str = "/api/v1/database/metadata";
    const DOWNLOADS: &str = "/api/v1/database/downloads";
    const ENTITLEMENT: &str = "/api/v1/entitlement";
    let at = "2026-10-20T00:00:00Z";
    let mut entitled: serde_json::Value = serde_json::from_str(ENTITLEMENT_BODY).unwrap();
    let plan = &entitled["plan"];
    entitled["plan"] = json!([plan["key"], plan["name"], plan["tier"]]);
    let checksums = |value| json!({"id":"vpn_ip_v1","format":"mmdb","checksums":value}).to_string();
    let columns = |value| {
        json!({"id":"vpn_ip_v1","updated":"2026-10-20","entries":1,
            "schema":{"csvgz":[value]}})
        .to_string()
    };
    let cases = [
        (LIST, family(at), "[[]]".to_owned()),
        (
            LIST,
            family(at),
            json!({"databases":[["vpn_ip","VPN IP","s","standard",at,
            null,null,null,true,"licensed",false,[]]]})
            .to_string(),
        ),
        (
            CHECKSUM,
            checksums(json!({"md5":"a","sha1":"b","sha256":"c","sha512":"d"})),
            checksums(json!(["a", "b", "c", "d"])),
        ),
        (
            METADATA,
            columns(json!({"name":"ip","type":"string","description":"IP address"})),
            columns(json!(["ip", "string", "IP address"])),
        ),
        (
            DOWNLOADS,
            attempt(at),
            json!({"downloads":[["vpn_ip_v1","csvgz","ok",false,true,
            1,302,null,null,null,at]]})
            .to_string(),
        ),
        (ENTITLEMENT, ENTITLEMENT_BODY.to_owned(), entitled.to_string()),
    ];
    let mut accepted = Vec::new();
    for (path, control, array) in cases {
        for (body, valid) in [(control, true), (array, false)] {
            let stub = Stub::start([(path.to_owned(), Route::ok(body))]).await;
            let client = stub.client().api_key("key").retries(1).build().expect("build");
            let result = match path {
                LIST => client.database().list().await.map(drop),
                CHECKSUM => {
                    client.database().checksums("vpn_ip_v1", DatabaseFormat::Mmdb).await.map(drop)
                }
                METADATA => client.database().metadata("vpn_ip_v1").await.map(drop),
                DOWNLOADS => client.database().downloads(None).await.map(drop),
                _ => client.my_entitlement().await.map(drop),
            };
            if valid {
                result.expect(path);
            } else if let Err(err) = result {
                assert_eq!(err.kind(), ErrorKind::ServerError, "{path}: {err}");
                assert_eq!(err.status(), Some(200), "{path}: {err}");
                assert_eq!(stub.count(), 2, "{path}: no retry");
            } else {
                accepted.push(path);
            }
        }
    }
    assert!(accepted.is_empty(), "arrays read as objects in {accepted:?}");
}

#[tokio::test]
async fn callers_can_still_read_a_stored_struct_written_as_a_sequence() {
    // The API always writes an object. A caller's format may use a sequence
    // of fields, even if the format describes itself as human readable.
    let saved = r#"{"ip":"8.8.8.8","vpn":["example"]}"#;
    let read = || {
        let answer: vpndetection::LookupResponse = serde_json::from_str(saved).expect("stored");
        assert_eq!(answer.vpn.unwrap().provider.as_deref(), Some("example"));
    };
    read();
    let stub = Stub::start([("/8.8.8.8".to_owned(), Route::ok(saved))]).await;
    let client = stub.client().no_cache().retries(0).build().expect("build");
    let err = client.lookup("8.8.8.8").await.expect_err("an array from the API");
    assert_eq!(err.kind(), ErrorKind::ServerError);
    read();
}
