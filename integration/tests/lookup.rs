// The published crate looking addresses up against the staging API.
//
// Nothing here pins a field COUNT. The tiers are asserted as a RELATION, each
// one serving a superset of the tier below it, so a pricing change stays a
// pricing change instead of arriving as a red SDK build. What a served answer
// must satisfy on every tier: ip and is_vpn always; a present flag is a real
// boolean; a field a higher tier serves is ABSENT on a lower one rather than
// false; a populated detail object carries its documented keys; an empty one
// means its flag is false.

use std::collections::BTreeSet;

use vpndetection::{BatchOptions, ErrorKind};
use vpndetection_integration::{
    MEMBERS, PROBE, RUNGS, STAGING, answer_for, assert_served_by_tier, client_fields, client_for,
    ladder_skip, observable, skip_unless,
};

#[tokio::test]
async fn a_lookup_without_a_key_answers_ip_and_is_vpn_at_the_least() {
    let answer = answer_for(&RUNGS[0]).await;

    assert_eq!(answer.wire.get("ip").and_then(|v| v.as_str()), Some(PROBE));
    assert!(answer.wire.get("is_vpn").is_some_and(|v| v.is_boolean()), "is_vpn is not a boolean");
    assert_served_by_tier(answer);
    println!("testing against {STAGING}");
}

#[tokio::test]
async fn a_key_reaches_the_wire_and_its_answer_keeps_its_shape() {
    for rung in RUNGS.iter().filter(|rung| rung.secret.is_some()) {
        // Per tier rather than for the whole test: a missing starter key must
        // not take the scale and max tiers down with it.
        if let Some(reason) = rung.skip_reason() {
            println!("SKIPPED: {reason}");
            continue;
        }
        // answer_for asserts the key reached the wire before handing anything
        // back, so a tier that silently ran unauthenticated fails here rather
        // than passing every comparison below vacuously.
        assert_served_by_tier(answer_for(rung).await);
    }
}

#[tokio::test]
async fn each_tier_serves_a_superset_of_the_tier_below() {
    skip_unless!(ladder_skip());

    let mut below: Option<&BTreeSet<String>> = None;
    let mut sets = Vec::new();
    for rung in observable() {
        let answer = answer_for(rung).await;
        // cap_reached marks an answer to a key: it is not a field a tier serves.
        let fields: BTreeSet<String> =
            answer.wire.keys().filter(|field| *field != "cap_reached").cloned().collect();
        println!("{}: {} fields", answer.tier, fields.len());
        sets.push((answer.tier, answer.widens, answer.capped(), fields));
    }

    for (tier, widens, spent, fields) in &sets {
        if let Some(lower) = below {
            for field in lower {
                // An answer marked cap_reached leaves out is_vpn, which a keyless
                // answer carries.
                if *spent && field == "is_vpn" {
                    continue;
                }
                assert!(
                    fields.contains(field),
                    "{tier} drops {field}, which the tier below serves"
                );
            }
            // Without this a run in which every key resolved to the same plan
            // would pass: identical sets satisfy containment in both directions.
            if *widens {
                assert!(
                    fields.len() > lower.len(),
                    "{tier} answers {} field(s) and the tier below answers {}, so it is no wider",
                    fields.len(),
                    lower.len()
                );
            }
        }
        if *tier != "free" {
            below = Some(fields);
        }
    }
}

#[tokio::test]
async fn a_free_plan_keys_answer_is_the_core_answer_and_no_paid_field() {
    skip_unless!(RUNGS[1].skip_reason());
    let answer = answer_for(&RUNGS[1]).await;
    let wire = &answer.wire;

    // The core answer, `is_vpn` included, on the organization's quota.
    for field in ["ip", "is_vpn", "is_tor", "is_relay", "is_anycast", "hostname", "location", "asn"]
    {
        assert!(wire.contains_key(field), "a free-plan key's answer carries {field}");
    }
    assert!(wire["is_vpn"].is_boolean(), "is_vpn is a boolean");
    // No paid field, ever: each reads absent, never false.
    for field in ["is_hosting", "is_cdn", "is_bot", "company", "abuse", "user_agent"] {
        assert!(!wire.contains_key(field), "a free-plan key's answer carries {field}");
    }
    let asn = wire["asn"].as_object().expect("asn is an object");
    assert!(!asn.contains_key("type"), "the AS's type is a paid member");
    assert_eq!(wire.get("cap_reached").and_then(|value| value.as_bool()), Some(false));
    assert_eq!(answer.result.cap_reached, Some(false), "the result carries cap_reached");
    assert_eq!(answer.result.is_hosting, None, "an absent is_hosting reads absent");
    assert!(!answer.raised, "a served answer is no raised quota_exceeded");
}

#[tokio::test]
async fn a_free_plan_keys_batch_of_two_is_refused_as_a_bad_request_once() {
    skip_unless!(RUNGS[1].skip_reason());
    let (client, recorder) = client_for(&RUNGS[1]).await;

    let answers = client.lookup_batch([PROBE, "8.8.8.8"], BatchOptions::new()).await;

    for ip in [PROBE, "8.8.8.8"] {
        let refused = answers[ip].as_ref().expect_err("a free-plan key's batch of two must fail");
        assert_eq!(refused.kind(), ErrorKind::BadRequest);
        assert_eq!(refused.status(), Some(402));
        assert!(!refused.retryable());
    }
    let paths: Vec<String> = recorder.facts().iter().map(|fact| fact.path.clone()).collect();
    assert_eq!(paths, ["/batch"], "one request, never retried");
}

#[tokio::test]
async fn a_free_plan_keys_batch_of_one_is_answered() {
    skip_unless!(RUNGS[1].skip_reason());
    let (client, recorder) = client_for(&RUNGS[1]).await;

    let answers = client.lookup_batch([PROBE], BatchOptions::new()).await;

    // Past the quota the whole request is a 429, which marks the entry
    // quota_exceeded, so which half a run sees depends on the quota's use.
    match &answers[PROBE] {
        Ok(served) => {
            assert_eq!(served.cap_reached, Some(false));
            let wire = recorder.json_body("/batch").expect("the batch's answer was captured");
            assert!(
                wire["results"][PROBE]["cap_reached"].is_boolean(),
                "the answer carries cap_reached"
            );
        }
        Err(err) => {
            assert_eq!(
                err.kind(),
                ErrorKind::QuotaExceeded,
                "a free-plan key's batch of one: {err}"
            );
            assert_eq!(err.status(), Some(429));
            assert!(!err.retryable(), "a spent quota is never retried");
        }
    }
}

#[tokio::test]
async fn a_field_a_higher_tier_serves_is_absent_on_a_lower_one_never_false() {
    skip_unless!(ladder_skip());

    let mut answers = Vec::new();
    for rung in observable() {
        answers.push(answer_for(rung).await);
    }

    // The positive half: a field the wire carried must have reached the result,
    // which is what makes a served `false` survive. A field the client does not
    // model at all is the API moving ahead of the pinned spec, not a drop, and
    // is reported as such.
    for answer in &answers {
        let held = client_fields(&answer.result);
        for field in answer.wire.keys() {
            assert!(
                held.contains(field),
                "{}: the wire served {field} and the client dropped it (or the pinned spec does \
                 not model it yet)",
                answer.tier
            );
        }
    }

    for (i, lower) in answers.iter().enumerate() {
        let higher: BTreeSet<&String> =
            answers[i + 1..].iter().flat_map(|answer| answer.wire.keys()).collect();
        let held = client_fields(&lower.result);
        for field in higher {
            if lower.wire.contains_key(field) {
                continue;
            }
            // The basics a capped key gets leave it out, and the result holds none.
            if field == "is_vpn" {
                assert!(lower.capped(), "{}: is_vpn is absent", lower.tier);
                assert_eq!(
                    lower.result.is_vpn, None,
                    "{}: an absent is_vpn reads absent",
                    lower.tier
                );
                continue;
            }
            assert!(
                !held.contains(field),
                "{field} is not in the {} plan, so the result must hold nothing for it",
                lower.tier
            );
        }
    }
}

#[tokio::test]
async fn a_bogon_is_answered_without_touching_the_network() {
    let (client, recorder) = client_for(&RUNGS[0]).await;

    let result = client.lookup("10.0.0.1").await.expect("a private address");

    assert!(result.is_bogon, "a private address must be answered locally");
    assert_eq!(result.is_vpn, Some(false), "a private address cannot be VPN infrastructure");
    assert!(vpndetection::is_bogon("10.0.0.1"), "the standalone function must agree");
    assert!(recorder.facts().is_empty(), "the bogon path reached the network");

    // Computed rather than served, so it carries every field whatever the plan.
    let wire = serde_json::to_value(&result.answer).expect("re-encoding the answer");
    for (name, _) in &MEMBERS {
        let flag = format!("is_{name}");
        assert_eq!(wire.get(&flag), Some(&serde_json::json!(false)), "{flag} on a bogon");
        let detail = wire.get(*name).unwrap_or_else(|| panic!("{name} must be present on a bogon"));
        let fields = detail.as_object().expect("a detail object");
        assert!(fields.is_empty(), "{name} must be present and EMPTY on a bogon: {detail}");
    }
    assert_eq!(wire.get("web"), Some(&serde_json::json!([])), "web on a bogon");
    assert_eq!(wire.get("hostname"), Some(&serde_json::json!("")), "hostname on a bogon");
}

#[tokio::test]
async fn a_batch_without_a_key_is_refused_once_and_its_bogon_still_answered() {
    let (client, recorder) = client_for(&RUNGS[0]).await;

    // Two addresses on the wire: a keyless batch of one is answered as its lookup.
    let answers = client.lookup_batch([PROBE, "8.8.8.8", "10.0.0.1"], BatchOptions::new()).await;

    let bogon = answers["10.0.0.1"].as_ref().expect("10.0.0.1 was not answered locally");
    assert!(bogon.is_bogon);
    let refused = answers[PROBE].as_ref().expect_err("a batch without a key must fail");
    assert_eq!(refused.kind(), ErrorKind::Unauthorized);
    assert_eq!(refused.status(), Some(401));
    assert!(!refused.retryable());
    let paths: Vec<String> = recorder.facts().iter().map(|fact| fact.path.clone()).collect();
    assert_eq!(paths, ["/batch"], "one request, never retried");
}

#[tokio::test]
async fn a_batch_collapses_duplicates_and_keeps_bogons_off_the_wire() {
    // A batch needs a paid plan, and starter is the cheapest.
    skip_unless!(RUNGS[2].skip_reason());
    let (client, recorder) = client_for(&RUNGS[2]).await;

    let answers = client
        .lookup_batch([PROBE, "8.8.8.8", PROBE, "10.0.0.1", "8.8.8.8"], BatchOptions::new())
        .await;

    // Rust keeps the map insertion-ordered, so the exact order is assertable
    // here where Go could only assert the set.
    let keys: Vec<&str> = answers.keys().map(String::as_str).collect();
    assert_eq!(keys, [PROBE, "8.8.8.8", "10.0.0.1"], "duplicates collapse, first-seen order holds");

    // One route, POST /batch, and the addresses read off the bodies it carried
    // rather than a request count, so a retry against a wobbling staging cannot
    // read as a failure to deduplicate.
    let facts = recorder.facts();
    let routes: BTreeSet<(&str, &str)> =
        facts.iter().map(|fact| (fact.method.as_str(), fact.path.as_str())).collect();
    assert_eq!(
        routes,
        BTreeSet::from([("POST", "/batch")]),
        "a batch is sent to POST /batch alone"
    );
    for fact in &facts {
        assert!(fact.carried_key, "the paid key never reached the wire");
        let distinct: BTreeSet<&String> = fact.ips.iter().collect();
        assert_eq!(distinct.len(), fact.ips.len(), "a chunk repeated an address: {:?}", fact.ips);
    }
    let sent: BTreeSet<&str> =
        facts.iter().flat_map(|fact| fact.ips.iter().map(String::as_str)).collect();
    assert_eq!(
        sent,
        BTreeSet::from([PROBE, "8.8.8.8"]),
        "the batch sent the wrong set of addresses"
    );

    let bogon = answers["10.0.0.1"].as_ref().expect("10.0.0.1 was not answered locally");
    assert!(bogon.is_bogon);
    for ip in [PROBE, "8.8.8.8"] {
        assert!(answers[ip].is_ok(), "{ip} failed: {:?}", answers[ip].as_ref().err());
    }
}
