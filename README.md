# [<img src="https://s3.vpndetection.io/vpndetection-public/brand/mark.svg" alt="VPNDetection" height="28"/>](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) VPNDetection Rust Client Library

[![crates.io](https://img.shields.io/crates/v/vpndetection.svg)](https://crates.io/crates/vpndetection)
[![docs.rs](https://img.shields.io/docsrs/vpndetection)](https://docs.rs/vpndetection)
[![license](https://img.shields.io/crates/l/vpndetection.svg)](LICENSE)

An async Rust client for VPN, proxy, Tor and relay checks, where a field your plan leaves out is a None the compiler makes you handle. The answers come from the [VPNDetection](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) API.

## Getting Started

```bash
cargo add vpndetection
cargo add tokio --features macros,rt-multi-thread
```

It builds on Rust 1.85 or newer. Put an API key in `VPNDETECTION_API_KEY`. [A free one](https://app.vpndetection.io/auth/signup?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) runs the program below, and you don't need a card to get it.

Say you run a playground, where anybody can write a program in the browser and run it on your servers. Somebody uses it to mine coins, and each time you ban their address they come back over a VPN with another. The service at your edge sees the address before a sandbox starts, so it can pick which kind they get:

```rust
use std::time::Duration;

use vpndetection::Client;

/// What kind of sandbox somebody gets.
async fn admit(client: &Client, ip: &str) -> &'static str {
    let result = match client.lookup(ip).await {
        Ok(result) => result,
        Err(err) => {
            eprintln!("{ip} runs unchecked: {err}");
            return "record";
        }
    };
    match (result.is_relay, result.is_tor, result.is_vpn) {
        (Some(true), _, _) => "allow", // Private Relay, or an office gateway
        (_, Some(true), _) => "refuse",
        (_, _, Some(true)) => "limit", // ten seconds of CPU
        _ => "allow",
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder()
        .api_key(std::env::var("VPNDETECTION_API_KEY")?)
        .timeout(Duration::from_secs(2))
        .retries(0)
        .build()?;
    println!("{}", admit(&client, "138.199.33.96").await);
    Ok(())
}
```

It prints `limit`, since NordVPN runs that address in Sydney. Ten seconds are plenty for somebody who is learning Rust over a VPN, and no use to a miner. The first arm that fits wins, so an iPhone on Private Relay is let in before any other flag is read. When no answer comes the program runs as usual, and the log keeps the address for you to look at afterwards.

The two seconds matter. Left alone, the client waits up to 30 for each of three tries, which is a long time to look at a Run button.

If your server hands you a `SocketAddr`, pass `addr.ip().to_string()`. With the port still on it, `138.199.33.96:443` is refused as `not a valid IP address`. Behind a load balancer or a CDN you'd be checking its address, and [the visitor's is in a header](https://docs.vpndetection.io/get-started/visitor-address?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust). In axum, [the middleware](https://docs.vpndetection.io/sdks/axum?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) can read it for you.

A `Client` is a handle, so clone it into as many tasks as you like. They all share one cache and one set of connections, which two clients built separately don't.

## Give `None` an arm of its own

Every key gets the three flags above. Now suppose the miner moves to a rented server, and you want to refuse those with `is_hosting`, which isn't in a free key's answer. With that key, both of these compile and neither ever fires:

```rust
result.is_hosting == Some(true)
result.is_hosting.unwrap_or(false)
```

Both turn `None` into a no, so the miner carries on and nothing tells you. A `match` without a `_` arm won't compile until you've said what `None` does:

```rust
match result.is_hosting {
    Some(true) => "refuse",
    Some(false) => "allow",
    None => {
        eprintln!("this key's plan doesn't answer is_hosting");
        "record"
    }
}
```

In a function that returns a `Result`, `result.is_hosting.ok_or("not in this key's plan")?` says the same in one line. Keep the rule below the relay arm, because many of iCloud Private Relay's addresses belong to a hosting network too.

The objects behind the flags are options as well, boxed ones, and `as_deref` gets you through both layers:

```rust
let service = result.vpn.as_deref().and_then(|vpn| vpn.provider_name.as_deref());
```

That is `Some("NordVPN")` on a [plan that names the service](https://vpndetection.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust), and `Some("")` for a VPN nobody can put a name to. Go by `is_vpn` when you decide, and keep the name for your notes.

The `resproxy` and `mobproxy` objects also say how the address matched, in `r#match` (written so because `match` is a Rust keyword). `ProxyMatch::Address` is this very address, and `ProxyMatch::Block` is another one in the same home's or phone's IPv6 /64, which is weaker evidence, so ask for more before you refuse on it.

## Two builds that can't reach the API

**A slim image has no root certificates.** In `debian:trixie-slim`, `build()` fails with `No CA certificates were loaded from the system`. Install `ca-certificates` in the image. You'll see this one, because the program stops as it starts.

**`default-features = false` takes TLS away.** The program compiles and runs, and every lookup fails as `Network` with a message that names the two TLS features, so everybody gets in unchecked. Name a backend when you turn the defaults off:

```toml
vpndetection = { version = "7", default-features = false, features = ["rustls-tls"] }
```

There is a `native-tls` feature too, for matching a `reqwest` that you already use with its defaults. Its name promises more than it does, since reqwest 0.13 picks rustls there as well. Neither one needs OpenSSL.

## Call it from code that isn't async

There's no blocking version of the client. Keep one runtime next to it instead:

```rust
let runtime = tokio::runtime::Runtime::new()?;
let result = runtime.block_on(client.lookup("138.199.33.96"))?;
```

`block_on` only borrows the runtime, so all your threads can use the same one. Don't make a new one for each lookup, since the open connection goes away with it and the next lookup starts with a TLS handshake. Inside an async function use `.await`, because `block_on` panics there.

## Match on why there's no answer

`err.kind()` tells you what to do about it:

| `ErrorKind` | You see it when | What to do |
| --- | --- | --- |
| `QuotaExceeded` | your organization's quota is used, so nobody is checked until it resets | tell whoever can [turn on overage or change the plan](https://docs.vpndetection.io/api/rate-limits?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust#past-your-quota) |
| `RateLimited` | lookups went out too fast | ask again after `err.retry_after()` |
| `Unauthorized` | the key is mistyped, revoked or past its date | put in another one |
| `Forbidden` | the key lacks a permission, or your server isn't one of its allowed addresses | [edit the key](https://docs.vpndetection.io/api/auth?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust#errors) |
| `BadRequest` | what you sent is no address, a setting made no sense, or a free key sent a list | fix the call |
| `ServerError`, `Network` | we failed, or nothing came back in time | do without, or ask later |
| `Io` | a database file couldn't be written whole | free some disk, or start the download again |

`err.retryable()` is true for `RateLimited`, `ServerError` and `Network`, and those have been tried again by the time you see them, unless you set `retries(0)`. (An `Error::Capped` counts as `QuotaExceeded`, though the API sends nothing today that would cause one.) What to do with a visitor nobody could check depends on what they came for, and [the go-live checklist](https://docs.vpndetection.io/get-started/production?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) goes through that.

When somebody closes the tab and your server drops the future, the lookup is dropped with it. Its answer isn't kept, and another task that was waiting for the same address sends a request of its own.

## Go through last night's runs

`lookup_batch` takes any number of addresses, on a [paid plan](https://vpndetection.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust):

```rust
use vpndetection::BatchOptions;

let addresses = ["138.199.33.96", "185.220.100.240", "130.237.28.40"];

for (ip, answer) in client.lookup_batch(addresses, BatchOptions::new()).await {
    match answer {
        Ok(result) if result.is_tor == Some(true) => println!("{ip} got in over Tor"),
        Ok(_) => {}
        Err(err) => eprintln!("{ip} wasn't checked: {err}"),
    }
}
```

There's no `?` after the `await`, because the call as a whole can't fail. Each address has a `Result` of its own, in the order you gave them, and one you list twice comes back once. With a free key you get `BadRequest` beside every address the client doesn't know yet. `BatchOptions::new().concurrency(2)` sends a big list more slowly.

## Check a bot that says it's Googlebot

The programs people share have pages of their own, and any script can call itself Googlebot while it copies them. Send its `User-Agent` along, and on a [plan that answers `user_agent`](https://vpndetection.io/pricing?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) you find out whether Google vouches for the address:

```rust
use vpndetection::middleware::names_crawler;
use vpndetection::{LookupOptions, Verdict};

async fn admit_page(client: &Client, ip: &str, agent: &str) -> &'static str {
    if names_crawler(agent) {
        let options = LookupOptions::new().user_agent(agent);
        if let Ok(result) = client.lookup_with(ip, options).await {
            match result.user_agent.as_deref().map(|claim| &claim.verdict) {
                Some(Verdict::Verified) => return "allow",
                Some(Verdict::Spoofed) if result.is_relay != Some(true) => return "refuse",
                _ => {}
            }
        }
    }
    admit(client, ip).await
}
```

`names_crawler` keeps this cheap. An answer is remembered for one address and one agent together, so if you sent every browser's agent, each of them would cost a lookup of its own. In a list, `BatchOptions::user_agents` takes the agents by address.

`Verdict` is `#[non_exhaustive]`, so the `_` arm has to be there. It gets the bots that nobody can confirm and any verdict we add later. [The guide to crawlers](https://docs.vpndetection.io/guides/verify-crawlers?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) says what else can happen.

## What the client already does

| It | Unless you say otherwise | Say so with |
| --- | --- | --- |
| remembers answers | for an hour, up to 10,000 addresses | `.cache(50_000, Duration::from_secs(6 * 3600))` or `.no_cache()` |
| tries again | twice, if another try could help | `.retries(n)` |
| stops waiting | 30 seconds into a try | `.timeout(duration)` |
| sends one request | when many tasks ask about one address at once | `.no_cache()` ends this too |
| splits a list | into requests of 1,000, eight at a time | `.concurrency(n)` |
| answers private addresses itself | with `is_bogon` true and every field filled in | `vpndetection::is_bogon(ip)` is that check alone |
| makes its own connections | through reqwest 0.13 | `.http_client(client)`, built with `redirect::Policy::none()` |

They all go on `Client::builder()`. A single call takes its own `retries` and `timeout` through `lookup_with`.

## Read your plan and usage

```rust
let account = client.my_entitlement().await?;
let usage = &account.usage;
println!("{}: {} of {} until {}", account.plan.name, usage.requests, usage.quota, usage.window_end);
```

Lookups stop at `usage.hard_limit`, and `None` there means that they don't. If your code branches on the plan, use `plan.key`, since a plan's name may change.

`client.my_ip()` looks up the address your service calls from. Run it before you limit the key to certain addresses, and you'll know which one to allow. It's a lookup like any other, and never comes from the cache.

## Turn Tor away without asking us

Tor nodes fit in a small file that every organization may download. The first key you're given can fetch it, and a key you make yourself needs the **Download databases** permission. This keeps your copy fresh, with `cargo add sha2` for the checksum:

```rust
use std::path::Path;

use sha2::{Digest, Sha256};
use vpndetection::{Client, DatabaseFormat};

/// Fetches the file if a newer one is out, and says whether it did.
async fn refresh(client: &Client, path: &Path) -> Result<bool, Box<dyn std::error::Error>> {
    let database = client.database();
    let published = database.checksums("tor_ip_v1", DatabaseFormat::Mmdb).await?;
    if let Ok(held) = tokio::fs::read(path).await {
        let sum: String = Sha256::digest(&held).iter().map(|byte| format!("{byte:02x}")).collect();
        if sum == published.sha256 {
            return Ok(false);
        }
    }
    database.download("tor_ip_v1", DatabaseFormat::Mmdb, path).await?;
    Ok(true)
}
```

Then read it with the `maxminddb` crate, and open it again whenever `refresh` returns `true`:

```rust
let tor = maxminddb::Reader::open_readfile("tor_ip_v1.mmdb")?;
if tor.lookup("185.220.100.240".parse()?)?.has_data() {
    println!("refuse");
}
```

`download` writes to a `.part` file and renames it at the end, so the old copy stays until the new one is whole. The client's timeout doesn't cut it short, however long it takes. `download_bytes` keeps the file in memory, which is fine for this one and a bad idea for those over a gigabyte. `download_url` gives you a link that expires. When a webhook has told you of a new build, pass its name to `download_with` within seven days, since older ones are gone.

`list()` shows every database and whether you have a license. The ID to download is one of its `versions`, never its `base`. `metadata(id)` has the size and the date, and without a license the download is `Forbidden`. [Ask for an evaluation license](https://vpndetection.io/contact?purpose=evaluation&subject=Evaluation+license&utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) if you'd like to try another. [Download a database by API](https://docs.vpndetection.io/integrations/database-api?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust) explains what each refusal means.

## For apps that sign people in

These calls are for a program whose own users have accounts with us. They never send your API key, so a `Client::new()` without one will do. What each scope and token is good for is under [Keys and sign-in](https://docs.vpndetection.io/api/auth?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust#oauth-tokens).

### Sign in with OAuth (device flow)

Only for programs we have registered, as our own command line tool is. The person opens a page in their browser, types the code and picks one of their keys:

```rust
use vpndetection::DeviceAuthorizationOptions;

let scope = DeviceAuthorizationOptions::new().scope("account.read apikeys.read apikeys.reveal");
let device = client.oauth().device_authorization_with(client_id, scope).await?;
println!("Open {} and type {}", device.verification_uri, device.user_code);

let token = client.oauth().poll_device_token(client_id, &device).await?;
```

The poll ends when they decide. A no is `OauthError::AccessDenied`, and `OauthError::ExpiredToken` means that nobody typed the code in time. The key is `token.apikey`, or `None` if they may not show it. To sign the program out, `revoke` its refresh token.

### Sign in with OAuth (authorization code)

This is the flow for an app of yours. Make a new PKCE pair for every sign-in:

```rust
use vpndetection::AuthorizationUrlOptions;

let pkce = client.oauth().create_pkce()?;
let options = AuthorizationUrlOptions::new().scope("apikeys.use").state(&state);
let page = client.oauth().authorization_url_with(client_id, redirect_uri, &pkce.challenge, options)?;
// The browser opens page, then comes back to redirect_uri with a code and your state.
let token = client
    .oauth()
    .exchange_authorization_code(client_id, &code, &pkce.verifier, redirect_uri)
    .await?;
```

Check that the state is yours before you spend the code, which works once. Your app never sees the person's key. The token is for our [MCP server](https://docs.vpndetection.io/integrations/mcp?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust), where it looks addresses up on that person's quota.

### Register a client

The client ID can be an https address where your app publishes its metadata. An app without one asks for an ID:

```rust
use vpndetection::RegisterOptions;

let options = RegisterOptions::new().client_name("Your app");
let app = client.oauth().register_with(&["http://127.0.0.1:8765/callback"], options).await?;
```

Pass `app.client_id` to the two calls above. A redirect address is https, or http on the person's own machine, and there the port may change. Nothing is stored until somebody approves the app, so you can register again when you've lost the ID.

## When a field is `None`

```rust
result.is_bot.is_none();      // your plan doesn't answer it, so nobody looked
result.is_bot == Some(false); // we looked, and no bot uses this address
```

Your key gets the same fields for every public address, so one lookup shows you which rules can work. [Plans and fields](https://docs.vpndetection.io/get-started/plans-and-fields?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust#a-missing-field-is-not-false) lists what each rule needs.

## Other Libraries

There are official VPNDetection client libraries available for many languages including PHP, Python, Go, Java, Ruby, and many popular frameworks such as Django, Rails, and Laravel. See our GitHub at https://github.com/vpndetection-io for more.

## About VPNDetection

VPN Detection API: Accurate anonymity detection identifying VPNs, residential proxies, hosting servers, Tor nodes, CDNs, relays and more.

[<picture><source media="(prefers-color-scheme: dark)" srcset="https://s3.vpndetection.io/vpndetection-public/brand/logo-dark.svg"><img src="https://s3.vpndetection.io/vpndetection-public/brand/logo.svg" alt="VPNDetection" height="40"/></picture>](https://vpndetection.io/?utm_source=readme&utm_medium=referral&utm_campaign=sdk-rust)

## License

This project is licensed under the [MIT License](LICENSE).
