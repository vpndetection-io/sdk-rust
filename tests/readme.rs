// Every code block in README.md, compiled but never run.
//
// The README is the API contract customers actually read, so a rename or a
// signature change that invalidates it should fail the build rather than reach
// a reader. Mirror any README edit here.
#![allow(unused, path_statements, clippy::no_effect, clippy::let_and_return)]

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

async fn getting_started() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder()
        .api_key(std::env::var("VPNDETECTION_API_KEY")?)
        .timeout(Duration::from_secs(2))
        .retries(0)
        .build()?;
    println!("{}", admit(&client, "138.199.33.96").await);
    Ok(())
}

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn two_ways_that_never_fire(result: &vpndetection::Lookup) {
    result.is_hosting == Some(true);
    result.is_hosting.unwrap_or(false);
}

fn three_arms(result: &vpndetection::Lookup) -> &'static str {
    match result.is_hosting {
        Some(true) => "refuse",
        Some(false) => "allow",
        None => {
            eprintln!("this key's plan doesn't answer is_hosting");
            "record"
        }
    }
}

fn one_line(result: &vpndetection::Lookup) -> Outcome<bool> {
    Ok(result.is_hosting.ok_or("not in this key's plan")?)
}

fn the_service(result: &vpndetection::Lookup) {
    let service = result.vpn.as_deref().and_then(|vpn| vpn.provider_name.as_deref());
}

fn blocking(client: &Client) -> Outcome<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let result = runtime.block_on(client.lookup("138.199.33.96"))?;
    Ok(())
}

async fn a_list(client: &Client) {
    use vpndetection::BatchOptions;

    let addresses = ["138.199.33.96", "185.220.100.240", "130.237.28.40"];

    for (ip, answer) in client.lookup_batch(addresses, BatchOptions::new()).await {
        match answer {
            Ok(result) if result.is_tor == Some(true) => println!("{ip} got in over Tor"),
            Ok(_) => {}
            Err(err) => eprintln!("{ip} wasn't checked: {err}"),
        }
    }
}

mod a_crawler {
    use super::{Client, admit};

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
}

fn the_table() -> Outcome<()> {
    use vpndetection::ErrorKind;

    let _ = [
        ErrorKind::QuotaExceeded,
        ErrorKind::RateLimited,
        ErrorKind::Unauthorized,
        ErrorKind::Forbidden,
        ErrorKind::BadRequest,
        ErrorKind::ServerError,
        ErrorKind::Network,
        ErrorKind::Io,
    ];
    let _ = Client::builder()
        .cache(50_000, Duration::from_secs(6 * 3600))
        .retries(1)
        .timeout(Duration::from_secs(2))
        .concurrency(2)
        .build()?;
    let _ = Client::builder().no_cache().build()?;
    let _ = vpndetection::BatchOptions::new().concurrency(2);
    vpndetection::is_bogon("10.0.0.5");
    Ok(())
}

async fn plan_and_usage(client: &Client) -> Outcome<()> {
    let account = client.my_entitlement().await?;
    let usage = &account.usage;
    println!(
        "{}: {} of {} until {}",
        account.plan.name, usage.requests, usage.quota, usage.window_end
    );
    let _ = (&usage.hard_limit, &account.plan.key, client.my_ip().await?);
    Ok(())
}

mod a_fresh_file {
    use std::path::Path;

    use sha2::{Digest, Sha256};
    use vpndetection::{Client, DatabaseFormat};

    /// Fetches the file if a newer one is out, and says whether it did.
    async fn refresh(client: &Client, path: &Path) -> Result<bool, Box<dyn std::error::Error>> {
        let database = client.database();
        let published = database.checksums("tor_ip_v1", DatabaseFormat::Mmdb).await?;
        if let Ok(held) = tokio::fs::read(path).await {
            let sum: String =
                Sha256::digest(&held).iter().map(|byte| format!("{byte:02x}")).collect();
            if sum == published.sha256 {
                return Ok(false);
            }
        }
        database.download("tor_ip_v1", DatabaseFormat::Mmdb, path).await?;
        Ok(true)
    }
}
// The README opens the file with the maxminddb crate, which this one does not depend on.

async fn device_flow(client: &Client, client_id: &str) -> Outcome<()> {
    use vpndetection::DeviceAuthorizationOptions;

    let scope = DeviceAuthorizationOptions::new().scope("account.read apikeys.read apikeys.reveal");
    let device = client.oauth().device_authorization_with(client_id, scope).await?;
    println!("Open {} and type {}", device.verification_uri, device.user_code);

    let token = client.oauth().poll_device_token(client_id, &device).await?;
    let _ = (token.apikey, client.oauth().revoke(client_id, "").await);
    Ok(())
}

async fn code_flow(
    client: &Client,
    client_id: &str,
    redirect_uri: &str,
    state: String,
    code: String,
) -> Outcome<()> {
    use vpndetection::AuthorizationUrlOptions;

    let pkce = client.oauth().create_pkce()?;
    let options = AuthorizationUrlOptions::new().scope("apikeys.use").state(&state);
    let page =
        client.oauth().authorization_url_with(client_id, redirect_uri, &pkce.challenge, options)?;
    // The browser opens page, then comes back to redirect_uri with a code and your state.
    let token = client
        .oauth()
        .exchange_authorization_code(client_id, &code, &pkce.verifier, redirect_uri)
        .await?;
    Ok(())
}

async fn register(client: &Client) -> Outcome<()> {
    use vpndetection::RegisterOptions;

    let options = RegisterOptions::new().client_name("Your app");
    let app = client.oauth().register_with(&["http://127.0.0.1:8765/callback"], options).await?;
    let _ = app.client_id;
    Ok(())
}

fn a_none(result: &vpndetection::Lookup) {
    result.is_bot.is_none(); // your plan doesn't answer it, so nobody looked
    result.is_bot == Some(false); // we looked, and no bot uses this address
}
