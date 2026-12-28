// A residential or mobile proxy's `match`: this address itself, or another one
// in its IPv6 /64. A datacenter proxy shares the type and is never served it.

mod support;

use serde_json::{Value, json};
use support::{Route, Stub};
use vpndetection::{ErrorKind, ProxyDetail, ProxyMatch};

fn matched(detail: &Option<Box<ProxyDetail>>) -> Option<ProxyMatch> {
    detail.as_ref()?.r#match.clone()
}

#[tokio::test]
async fn a_proxys_detail_says_how_the_address_matched() {
    let body = json!({
        "ip": "45.83.91.1",
        "is_vpn": false,
        "resproxy": {"match": "address"},
        "mobproxy": {"match": "block"},
        "dcproxy": {"provider": "x"},
    });
    let unknown = json!({"ip": "45.83.91.2", "is_vpn": false, "resproxy": {"match": "range"}});
    let stub = Stub::start([
        ("/45.83.91.1".to_owned(), Route::ok(body.to_string())),
        ("/45.83.91.2".to_owned(), Route::ok(unknown.to_string())),
    ])
    .await;
    let client = stub.client().retries(0).build().expect("build");

    let result = client.lookup("45.83.91.1").await.expect("lookup");
    assert_eq!(matched(&result.resproxy), Some(ProxyMatch::Address));
    assert_eq!(matched(&result.mobproxy), Some(ProxyMatch::Block));
    assert_eq!(matched(&result.dcproxy), None);

    let result = client.lookup("45.83.91.2").await.expect("an unknown match reads");
    assert_eq!(matched(&result.resproxy), Some(ProxyMatch::Other("range".to_owned())));
}

#[test]
fn the_proxy_match_readers_agree_with_the_wire() {
    for value in [ProxyMatch::Address, ProxyMatch::Block, ProxyMatch::Other("range".to_owned())] {
        let wire: Value = serde_json::to_value(&value).expect("serialize");
        assert_eq!(wire, json!(value.as_str()));
        assert_eq!(value.to_string(), value.as_str());
    }
}

#[tokio::test]
async fn a_match_of_the_wrong_type_or_null_fails_the_call() {
    for wrong in [json!(1), json!(null), json!([])] {
        let body = json!({"ip": "45.83.91.1", "is_vpn": false, "resproxy": {"match": wrong}});
        let stub = Stub::start([("/45.83.91.1".to_owned(), Route::ok(body.to_string()))]).await;
        let client = stub.client().retries(0).build().expect("build");

        let err = client.lookup("45.83.91.1").await.expect_err("an unreadable answer");

        assert_eq!(err.kind(), ErrorKind::ServerError, "{wrong}: {err}");
    }
}
