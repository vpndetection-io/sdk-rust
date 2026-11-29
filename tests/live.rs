// A smoke test against the real API, ignored by default so `cargo test` stays
// offline and costs no quota. Set VPNDETECTION_API_KEY to exercise a key's
// fields; without one it runs without a key.
//
//     cargo test --test live -- --ignored --nocapture

use vpndetection::Client;

#[tokio::test]
#[ignore = "queries the real API"]
async fn live_lookup() {
    let key = std::env::var("VPNDETECTION_API_KEY").ok().filter(|k| !k.is_empty());
    let mut builder = Client::builder();
    if let Some(key) = &key {
        builder = builder.api_key(key);
    }
    let client = builder.build().expect("build");

    let vpn = client.lookup("45.83.91.1").await.expect("lookup 45.83.91.1");
    println!(
        "45.83.91.1: is_vpn={:?} is_bogon={} is_hosting={:?} vpn={:?}",
        vpn.is_vpn, vpn.is_bogon, vpn.is_hosting, vpn.vpn
    );
    assert_eq!(vpn.is_vpn, Some(true), "45.83.91.1 should be VPN infrastructure");

    let clean = client.lookup("1.1.1.1").await.expect("lookup 1.1.1.1");
    println!(
        "1.1.1.1: is_vpn={:?} is_bogon={} is_hosting={:?}",
        clean.is_vpn, clean.is_bogon, clean.is_hosting
    );
    assert_eq!(clean.is_vpn, Some(false), "1.1.1.1 should not be VPN infrastructure");

    if key.is_none() {
        // The one assertion a stub cannot make honestly: an answer without a key
        // does not include is_hosting, so it is ABSENT rather than false.
        assert_eq!(clean.is_hosting, None, "an answer without a key does not include is_hosting");
    }
}
