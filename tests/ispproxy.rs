// ISP Proxy IP: `is_ispproxy` and its `ispproxy` detail, which have their own
// shape (a `confidence` and no `hits`), read like every other paid member: absent
// when the plan leaves them out, never `false` or an empty object.

mod support;

use chrono::NaiveDate;
use support::{Route, Stub};
use vpndetection::{ErrorKind, IspproxyConfidence, IspproxyDetail};

const ISP_PROXY: &str = r#"{
    "ip": "45.83.91.1",
    "is_vpn": false,
    "is_mobproxy": false,
    "is_ispproxy": true,
    "ispproxy": {
        "provider": "brightdata",
        "provider_name": "Bright Data",
        "first_seen": "2026-08-11",
        "last_seen": "2026-09-02",
        "confidence": "medium"
    }
}"#;

fn with_confidence(value: &str) -> String {
    ISP_PROXY.replace(r#""confidence": "medium""#, &format!(r#""confidence": {value}"#))
}

#[tokio::test]
async fn an_isp_proxy_answer_reads_every_member() {
    let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(ISP_PROXY))]).await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("lookup");

    assert_eq!(result.is_ispproxy, Some(true));
    assert!(result.is_ispproxy_or_false());
    let detail = result.ispproxy.as_ref().expect("the detail");
    assert_eq!(detail.provider.as_deref(), Some("brightdata"));
    assert_eq!(detail.provider_name.as_deref(), Some("Bright Data"));
    assert_eq!(detail.first_seen, NaiveDate::from_ymd_opt(2026, 8, 11));
    assert_eq!(detail.last_seen, NaiveDate::from_ymd_opt(2026, 9, 2));
    let confidence = detail.confidence.as_ref().expect("confidence");
    assert_eq!(confidence, &IspproxyConfidence::Medium);
    assert_eq!(confidence.as_str(), "medium");
    assert_eq!(confidence.to_string(), "medium");
}

/// The API may add a confidence: it is handed back as served, never a failed lookup.
#[tokio::test]
async fn a_confidence_this_release_was_not_built_with_is_handed_back_as_served() {
    for served in ["very-high", "HIGH", ""] {
        let body = with_confidence(&format!("{served:?}"));
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body))]).await;
        let client = stub.client().retries(0).build().expect("build");

        let result =
            client.lookup("45.83.91.1").await.unwrap_or_else(|e| panic!("{served:?}: {e}"));

        let confidence = result.ispproxy.as_ref().and_then(|d| d.confidence.clone());
        assert_eq!(confidence, Some(IspproxyConfidence::Other(served.to_owned())), "{served:?}");
        assert_eq!(confidence.expect("confidence").as_str(), served);
    }
    for served in ["1", "true", "[]", r#"{"level":"high"}"#] {
        let stub =
            Stub::start([("/45.83.91.1".to_owned(), Route::ok(with_confidence(served)))]).await;
        let client = stub.client().retries(0).build().expect("build");

        let err = client.lookup("45.83.91.1").await.expect_err(served);

        assert_eq!(
            err.kind(),
            ErrorKind::ServerError,
            "{served}: a value of another type is refused"
        );
    }
}

/// A free key's answer has neither member: they read absent, never `false`, and a
/// flag that is false carries an empty object.
#[tokio::test]
async fn an_answer_without_the_members_reads_absent_never_false() {
    let stub = Stub::start([
        ("/1.1.1.1".to_owned(), Route::ok(r#"{"ip":"1.1.1.1","is_vpn":false}"#)),
        (
            "/8.8.8.8".to_owned(),
            Route::ok(r#"{"ip":"8.8.8.8","is_vpn":false,"is_ispproxy":false,"ispproxy":{}}"#),
        ),
    ])
    .await;
    let client = stub.client().build().expect("build");

    let free = client.lookup("1.1.1.1").await.expect("lookup");
    assert_eq!(free.is_ispproxy, None);
    assert!(free.ispproxy.is_none(), "an absent detail is not an empty one");
    assert!(!free.is_ispproxy_or_false(), "an absent flag reads as false through the reader");

    let paid = client.lookup("8.8.8.8").await.expect("lookup");
    assert_eq!(paid.is_ispproxy, Some(false));
    assert_eq!(
        paid.ispproxy.as_deref(),
        Some(&IspproxyDetail::default()),
        "{{}} when the flag is false"
    );
}

/// A private address is answered locally in the widest shape, this member included.
#[tokio::test]
async fn a_bogon_is_not_an_isp_proxy() {
    let stub = Stub::start([]).await;
    let client = stub.client().build().expect("build");

    let result = client.lookup("10.0.0.1").await.expect("lookup");

    assert_eq!(result.is_ispproxy, Some(false));
    assert_eq!(result.ispproxy.as_deref(), Some(&IspproxyDetail::default()));
    assert_eq!(stub.count(), 0, "a bogon must not reach the network");
}
