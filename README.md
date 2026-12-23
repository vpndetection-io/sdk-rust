# [<img src="https://s3.vpndetection.io/vpndetection-public/brand/mark.svg" alt="VPNDetection" height="28"/>](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) VPNDetection Rust Client Library

[![crates.io](https://img.shields.io/crates/v/vpndetection.svg)](https://crates.io/crates/vpndetection)
[![docs.rs](https://img.shields.io/docsrs/vpndetection)](https://docs.rs/vpndetection)
[![license](https://img.shields.io/crates/l/vpndetection.svg)](LICENSE)

The official Rust client library for the [VPNDetection](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) API.

It tells you whether an IP address is a VPN, residential proxy, Tor node, relay or hosting server.

## Getting Started

```bash
cargo add vpndetection
```

Requires Rust 1.85 or newer. Everything is `async` and runs on tokio.

## Usage

**Start with a free API key**, no card needed: create one in the [console](https://app.vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) and pass it in. A free key returns the core fields on its organization's quota: `ip`, `is_bogon`, `is_vpn`, Tor and relay detection with their detail, `is_anycast`, `hostname` (the reverse DNS name), country-level `location` and `asn` with the AS's country and RPKI status but without its `type`. Past the quota, each lookup fails as `QuotaExceeded` until the quota resets. A paid plan answers more fields, at the volume you need ([pricing](https://vpndetection.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)).

```rust
use vpndetection::{Client, ErrorKind};

let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;

match client.lookup("45.83.91.1").await {
    Ok(result) => {
        println!("{:?}", result.is_vpn);            // Some(true)
        println!("{:?}", result.is_anycast);        // Some(false): not an anycast address
        if let Some(location) = result.location.as_deref() {
            println!("{}", location.country);       // the ISO 3166 country code
        }
        if let Some(asn) = result.asn.as_deref() {
            println!("{}", asn.name);               // who runs the announcing network
        }
    }
    // The organization's quota is spent: every lookup fails like this until it resets.
    Err(err) if err.kind() == ErrorKind::QuotaExceeded => println!("{err}"),
    Err(err) => return Err(err.into()),
}
```

A spent quota is a `429` without `Retry-After`, which fails the call as `QuotaExceeded` and is never retried. See [Errors](#errors).

### On a paid plan

A paid plan answers more fields, each plan its own set ([pricing](https://vpndetection.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)): `is_hosting`, `is_cdn` and the five proxy flags as well (`is_resproxy`, `is_dcproxy`, `is_mobproxy`, `is_ispproxy` and `is_pubproxy`; `is_ispproxy` and its `ispproxy` detail are for ISP proxies, proxy servers in datacenters on address space an internet service provider registers or announces), `is_bot` (whether a bot such as a crawler uses the address), the carrier and satellite flags, the five service flags (SSH, SMTP, web, DNS resolver and BitTorrent), `bot` (whose bot it is and whether its operator vouches for the address), city-level `location`, the network's `type` in `asn`, the `company` and the `abuse` contact, the provider (its ID and its name), confidence and last-seen detail behind each flag, and `user_agent` when you send one ([below](#is-that-crawler-real)). A lookup fails as `QuotaExceeded` once a key's organization has spent its quota with overage off, or reached its overage cap ([a capped answer](#errors)). A field your plan does not answer is absent from the answer.

```rust
let result = client.lookup("45.83.91.1").await?;
println!("{:?}", result.is_vpn);                // Some(true)
println!("{:?}", result.is_hosting);            // Some(true), on a plan that answers it

if let Some(vpn) = result.vpn.as_deref() {
    println!("{:?}", vpn.provider);             // Some("nordvpn"), on a plan that answers it
}
if let Some(bot) = result.bot.as_deref() {
    println!("{:?}", bot.agents);               // Some(["Googlebot"]) for a crawler's address, on a plan that answers it
}
```

Every setting has a default, and `Client::builder()` is where you change one:

```rust
let key = std::env::var("VPNDETECTION_API_KEY")?;
let client = Client::builder().api_key(key).concurrency(32).retries(4).build()?;
```

Each attempt at a request gives up after 30 seconds, and `timeout` changes that. A database download isn't bound by it, since a large one runs for minutes:

```rust
use std::time::Duration;

let client = Client::builder().api_key(key).timeout(Duration::from_secs(5)).build()?;
```

### Is that crawler real?

Pass the `User-Agent` header of the request you are deciding on, and on a plan that answers it, the answer carries `user_agent`: the agent it names and whether this address bears it out. A real Googlebot's address reads `verified`, and a scraper posing as Googlebot `spoofed`:

```rust
use vpndetection::{BatchOptions, LookupOptions, Verdict};

let result = client
    .lookup_with("66.249.66.1", LookupOptions::new().user_agent(user_agent))
    .await?;
if let Some(ua) = result.user_agent.as_deref() {
    println!("{} {}", ua.agent, ua.verdict);     // Googlebot verified
    let real_crawler = ua.verdict == Verdict::Verified;
}
```

The verdict is `verified`, `spoofed`, `unverifiable` (a bot nothing can confirm) or `not_bot` (a browser, an app or a script). An answer is cached on the address and the agent together, so the same address with another agent is a request of its own. An empty agent is none, a long one is sent whole, a free key's answer carries no verdict, and a private or reserved address is answered locally without one. `my_ip_with` takes one too, and a batch takes each address's agent keyed by the address as you list it:

```rust
let results = client
    .lookup_batch(
        ["66.249.66.1", "8.8.8.8"],
        BatchOptions::new().user_agents([("66.249.66.1", user_agent)]),
    )
    .await;
```

### Your own address

```rust
let result = client.my_ip().await?;
println!("{}", result.ip);   // the address we saw this call come from
```

Same answer `lookup` would give for that address, and the same cost against your quota. It is deliberately not cached: which address you are is the whole question, and a machine that moves between networks would otherwise be told where it used to be.

### Your plan and usage

```rust
let acct = client.my_entitlement().await?;
println!("{}", acct.plan.name);           // the plan's name, what to show
println!("{}", acct.plan.key);            // the plan's key, what to compare against
println!("{}", acct.usage.requests);      // 580
println!("{}", acct.usage.window_end);    // when the quota resets
```

Usage counts against your organization's quota, from `window_start` to `window_end`: the same number a lookup is gated on. `hard_limit` is where answers stop (on the free plan, the quota); `None` means never, the normal state of a paid plan with no overage cap, which is not the same as zero.

Show `plan.name` and compare against `plan.key`: a plan's name can change, and its key never does. A tier the API adds later comes back as the string it served, so check for the tiers you know rather than assuming the list is complete.

`my_ip_with` and `my_entitlement_with` take this call's own retry budget and timeout, the same as `lookup_with`.

### Batch lookup

Look up many addresses at once. Bogons and cached answers are handled locally, and everything else goes to the batch endpoint in chunks of up to 1000 addresses, in parallel. The batch endpoint needs a paid plan:

```rust
use vpndetection::BatchOptions;

let results = client
    .lookup_batch(["45.83.91.1", "8.8.8.8", "1.1.1.1"], BatchOptions::new())
    .await;

for (ip, result) in &results {
    match result {
        Ok(result) => println!("{ip}: {:?}", result.is_vpn),
        Err(err) => eprintln!("{ip}: {err}"),
    }
}
```

Results are keyed by address and in the order you first listed each one, so duplicates in your list collapse into a single entry and one address failing never loses the rest: it carries its error as its value, with the status the API would have given that address on its own. An address the API answers with a `429` carries its own `quota_exceeded` error, and the rest of the batch is answered; a `429` for a whole request marks every address in it the same way. An answer whose `cap_reached` is true (none is today) is that entry's `quota_exceeded` error, with the answer as its `result()`.

There's no limit on how many addresses you pass. How many chunks are in flight at once, how many times a failed chunk is retried, and how long each attempt may take are configurable per call:

```rust
let results = client
    .lookup_batch(
        many_ips,
        BatchOptions::new().concurrency(4).retries(4).timeout(Duration::from_secs(10)),
    )
    .await;
```

### Caching

Answers are cached by default, so repeat lookups of the same address are free:

```rust
let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;

let result = client.lookup("45.83.91.1").await?;
println!("{:?}", result.is_vpn);    // Some(true), API request

let result2 = client.lookup("45.83.91.1").await?;
println!("{:?}", result2.is_vpn);   // Some(true), no API request, result was cached
```

An answer whose `cap_reached` is true (none is today) is cached for 60 seconds at most, and each lookup it answers within that time fails with `quota_exceeded` again, without a request.

You can change the default cache variables (max size, TTL, etc) on initialization, or even disable it:

```rust
use std::time::Duration;

let key = std::env::var("VPNDETECTION_API_KEY")?;
let client = Client::builder().api_key(key.clone()).cache(50_000, Duration::from_secs(6 * 60 * 60)).build()?;
let client_no_cache = Client::builder().api_key(key).no_cache().build()?;
```

### Private and reserved addresses

Private, loopback, link-local, documentation and multicast addresses (and their IPv6 equivalents, including the 6to4 and Teredo ranges) can never be VPN or proxy infrastructure. The library answers them locally, so they cost no request and no quota:

```rust
let result = client.lookup("192.168.1.1").await?;
result.is_bogon;   // true, this answer was computed rather than served
result.is_vpn;     // Some(false)
```

Because the answer is computed rather than served, it always carries every field, whatever plan you are on. Do not read your plan's shape off a private address.

The check is available on the client, which is handy when your inputs are addresses anyway:

```rust
client.is_bogon("10.0.0.1");   // true
client.is_bogon("8.8.8.8");    // false
```

It is also callable on its own, if you want it without a client:

```rust
vpndetection::is_bogon("10.0.0.1");   // true
```

### Errors

Failures return a `vpndetection::Error` carrying a `kind()` and a `retryable()` flag:

```rust
use vpndetection::ErrorKind;

match client.lookup("1.1.1.1").await {
    Ok(result) => println!("{:?}", result.is_vpn),
    Err(err) => println!("{} {}", err.kind(), err.retryable()),
}
```

`kind()` is one of `BadRequest`, `Unauthorized`, `Forbidden`, `RateLimited`, `QuotaExceeded`, `ServerError`, `Network` or `Io`, the last of which is a database transfer that could not be written or that ended early.

Note that `RateLimited` and `QuotaExceeded` both arrive as HTTP 429 and are not the same thing. A rate limit is when the API faces extreme traffic bursts and so retrying later works; a spent quota is a `429` without `Retry-After` and lasts until the quota resets (or, for a paid key's overage cap, until it is raised). The library retries rate limits for you, but never a spent quota.

A `QuotaExceeded` can also arrive as an answer, with status 200. If an answer ever carries `cap_reached` true (none does today), the call fails as `Error::Capped { result }`, whose `kind()` is `QuotaExceeded`, never retried, so an integration that reads the answer cannot run on without the fields it was built on without anyone noticing. `result`, which `err.result()` also returns, is the answer, and a batch entry's value is that error. No option turns this off: catching the error is the one way to carry on. A private address never raises it.

### Database downloads

If your key carries the `db.download` scope, the licensed databases are available through `client.database()`. A license covers a database FAMILY, so the ID you download comes from one of its `versions`:

```rust
use vpndetection::DatabaseFormat;

let families = client.database().list().await?;

let url = client.database().download_url("vpn_ip_extended_v1", DatabaseFormat::Mmdb).await?;
let raw = client.database().download_bytes("cdn_ip_v1", DatabaseFormat::Csvgz).await?;
let written = client.database().download("vpn_ip_extended_v1", DatabaseFormat::Mmdb, "./vpn_ip.mmdb").await?;
```

`Standing`, `LicenseType`, `DatabaseFormat` and a download's `DownloadOutcome` are `#[non_exhaustive]`: a value we add after your release comes back as `Other`, carrying it as we sent it, rather than failing the call, so give a `match` on one a `_` arm. `as_str()` and `{}` print the value as the API spells it. A format read off an answer goes to a download by reference (`&version.formats[0].format`), and one your release was not built with is refused before the request is sent.

`download_url` hands back a time-limited link so you can run the transfer yourself. `download` streams to disk through a neighboring `.part` file, so nothing bigger than a chunk is ever held in memory and a transfer that dies half way leaves no truncated file. `download_bytes` holds the whole file in memory, and the catalog runs from `cdn_ip_v1` at 10 KB to `resproxy_ip_90d_v1` at 1.79 GB, so use `download` for anything you have not measured.

From 5.10.0, `download_url_with`, `download_with` and `download_bytes_with` take a `DownloadOptions` naming the build a `database.updated` webhook names, so the file is the one whose `sha256` the webhook carries rather than whatever is live by the time you ask. The three without it fetch the live build. A build is kept 7 days, and one pruned since is a `BadRequest` with status 410:

```rust
use vpndetection::DownloadOptions;

// dataset and build from a database.updated webhook's data
let path = format!("./{dataset}.mmdb");
let options = DownloadOptions::new().build(build);
let written = client.database().download_with(dataset, DatabaseFormat::Mmdb, &path, options).await?;
```

### Sign in with OAuth (device flow)

A program running on the person's own machine can let them sign in with a browser and pick one of their API keys, instead of asking them to paste it:

```rust
use vpndetection::{Client, DeviceAuthorizationOptions};

let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;
let scope = DeviceAuthorizationOptions::new().scope("account.read apikeys.read apikeys.reveal");
let device = client.oauth().device_authorization_with("your-client-id", scope).await?;
println!("Open {} and enter {}", device.verification_uri, device.user_code);

let token = client.oauth().poll_device_token("your-client-id", &device).await?;
let Some(apikey) = token.apikey else {
    return Err("no API key came back: none was picked, or it cannot be shown again".into());
};
let keyed = Client::builder().api_key(apikey).build()?;
```

A denied sign-in fails with `OauthError::AccessDenied` and a code that ran out with `OauthError::ExpiredToken`. `client.oauth().revoke("your-client-id", &refresh_token)` signs the machine out again. Only a client we registered, such as our CLI, can use the device flow: an app of your own signs people in with the authorization code flow below.

### Sign in with OAuth (authorization code)

An app that can take a browser redirect signs the person in there instead, with a PKCE pair made for that one sign-in:

```rust
use vpndetection::{AuthorizationUrlOptions, Client};

let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;
let redirect_uri = "http://127.0.0.1:8765/callback";
let pkce = client.oauth().create_pkce()?;

let opts = AuthorizationUrlOptions::new().scope("apikeys.use").state("your-state");
let url =
    client.oauth().authorization_url_with("your-client-id", redirect_uri, &pkce.challenge, opts)?;
// Open url in the browser. Its redirect to redirect_uri carries code and state.
let token = client
    .oauth()
    .exchange_authorization_code("your-client-id", &code, &pkce.verifier, redirect_uri)
    .await?;
```

Check that `state` came back as you sent it before you exchange `code`, which works once. The client ID can also be the https URL of a client metadata document your app serves, and such an app is never handed a key, so `token.apikey` stays `None`.

### Register a client

An app with no client ID, and no client metadata document to use as one, registers itself, then signs in with the `client_id` it gets back as the client ID for `authorization_url` and `exchange_authorization_code`:

```rust
let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;
let opts = RegisterOptions::new().client_name("Your App");
let registration =
    client.oauth().register_with(&["http://127.0.0.1:8765/callback"], opts).await?;
```

Each redirect URI must be https on a public host name, or http on a loopback address, which then matches any port. Nothing is kept until a person approves the client, so an app with no client ID saved can simply register again.

### TLS backends

Every request goes over `rustls`, so the crate builds with no system libraries at all. The `native-tls` feature turns on `reqwest`'s own default backend instead, and since `reqwest` 0.13 that is `rustls` too, so it does not link the platform's TLS. You only need it to match a `reqwest` you already depend on with its own defaults:

```toml
vpndetection = { version = "7", default-features = false, features = ["native-tls"] }
```

### Calling from synchronous code

There is no blocking facade, on purpose: `reqwest::blocking` builds its own runtime and panics when constructed inside one, so a facade would fail for exactly the callers most likely to reach for it. If you have no runtime, make the cost visible instead:

```rust
let runtime = tokio::runtime::Runtime::new()?;
let client = Client::builder()
    .api_key(std::env::var("VPNDETECTION_API_KEY")?)
    .build()?;
let result = runtime.block_on(client.lookup("45.83.91.1"))?;
```

### Absent is not false

A free key's answer leaves out `is_hosting`, `is_cdn`, the five proxy flags (`is_ispproxy` among them), `is_bot`, the carrier, satellite and service flags, `bot`, `user_agent`, `company` and `abuse`, the network's `type` in `asn` among the paid members of the shared objects, and of the detail behind each flag it answers only Tor's and relay's. Every field beyond `ip` is an `Option`, because your key decides which of them the API sends, `is_vpn` and `asn.type` included, so a field an answer leaves out never reads `false` or `""`. `None` means "not in your plan", which is not the same answer as `Some(false)`, which means "checked, and no". `cap_reached` is false on a served answer, and one whose `cap_reached` is true (none is today) fails the call with `quota_exceeded` and rides on the error's `result()`.

```rust
result.is_hosting.unwrap_or(false);   // when you only want the flag
result.is_hosting.is_none();          // on a free key: not in your plan
result.asn.as_deref().map(|asn| asn.r#type.is_none()); // Some(true) on a free key: not in your plan
result.cap_reached == Some(false);    // a served answer; one with it true fails the call
```

## Other Libraries

There are official VPNDetection client libraries available for many languages including PHP, Python, Go, Java, Ruby, and many popular frameworks such as Django, Rails, and Laravel. See our GitHub at https://github.com/vpndetection-io for more.

## About VPNDetection

VPN Detection API: Accurate anonymity detection identifying VPNs, residential proxies, hosting servers, Tor nodes, CDNs, relays and more.

[<picture><source media="(prefers-color-scheme: dark)" srcset="https://s3.vpndetection.io/vpndetection-public/brand/logo-dark.svg"><img src="https://s3.vpndetection.io/vpndetection-public/brand/logo.svg" alt="VPNDetection" height="40"/></picture>](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)

## License

This project is licensed under the [MIT License](LICENSE).
