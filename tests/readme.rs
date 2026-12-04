// Every code block in README.md, compiled but never run.
//
// The README is the API contract customers actually read, so a rename or a
// signature change that invalidates it should fail the build rather than reach
// a reader. Mirror any README edit here.
#![allow(unused, path_statements, clippy::no_effect)]

use std::time::Duration;
use vpndetection::{
    AuthorizationUrlOptions, BatchOptions, Client, DatabaseFormat, DeviceAuthorizationOptions,
    ErrorKind, OauthError, RegisterOptions,
};

async fn snippets() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    match client.lookup("45.83.91.1").await {
        Ok(result) => {
            println!("{:?}", result.is_vpn);
            println!("{:?}", result.is_anycast);
            if let Some(location) = result.location.as_deref() {
                println!("{}", location.country);
            }
            if let Some(asn) = result.asn.as_deref() {
                println!("{}", asn.name);
            }
        }
        Err(err) if err.kind() == ErrorKind::QuotaExceeded => println!("{err}"),
        Err(err) => return Err(err.into()),
    }

    let result = client.lookup("45.83.91.1").await?;
    println!("{:?}", result.is_vpn);
    println!("{:?}", result.is_hosting);
    if let Some(vpn) = result.vpn.as_deref() {
        println!("{:?}", vpn.provider);
    }
    if let Some(bot) = result.bot.as_deref() {
        println!("{:?}", bot.agents);
    }

    let user_agent = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";
    let result = client
        .lookup_with("66.249.66.1", vpndetection::LookupOptions::new().user_agent(user_agent))
        .await?;
    if let Some(ua) = result.user_agent.as_deref() {
        println!("{} {}", ua.agent, ua.verdict);
        let real_crawler = ua.verdict == vpndetection::Verdict::Verified;
    }
    let results = client
        .lookup_batch(
            ["66.249.66.1", "8.8.8.8"],
            BatchOptions::new().user_agents([("66.249.66.1", user_agent)]),
        )
        .await;

    let key = std::env::var("VPNDETECTION_API_KEY")?;
    let client = Client::builder().api_key(key.clone()).concurrency(32).retries(4).build()?;
    let client = Client::builder().api_key(key).timeout(Duration::from_secs(5)).build()?;

    let acct = client.my_entitlement().await?;
    println!("{}", acct.plan.name);
    println!("{}", acct.plan.key);
    println!("{}", acct.usage.requests);
    println!("{}", acct.usage.window_end);

    let results =
        client.lookup_batch(["45.83.91.1", "8.8.8.8", "1.1.1.1"], BatchOptions::new()).await;
    for (ip, result) in &results {
        match result {
            Ok(result) => println!("{ip}: {:?}", result.is_vpn),
            Err(err) => eprintln!("{ip}: {err}"),
        }
    }
    let many_ips = vec!["1.1.1.1".to_owned()];
    let results = client
        .lookup_batch(
            many_ips,
            BatchOptions::new().concurrency(4).retries(4).timeout(Duration::from_secs(10)),
        )
        .await;

    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    let result = client.lookup("45.83.91.1").await?;
    println!("{:?}", result.is_vpn);
    let result2 = client.lookup("45.83.91.1").await?;
    println!("{:?}", result2.is_vpn);

    let key = std::env::var("VPNDETECTION_API_KEY")?;
    let client = Client::builder()
        .api_key(key.clone())
        .cache(50_000, Duration::from_secs(6 * 60 * 60))
        .build()?;
    let client_no_cache = Client::builder().api_key(key).no_cache().build()?;

    let result = client.lookup("192.168.1.1").await?;
    result.is_bogon;
    result.is_vpn;

    client.is_bogon("10.0.0.1");
    client.is_bogon("8.8.8.8");
    vpndetection::is_bogon("10.0.0.1");

    match client.lookup("1.1.1.1").await {
        Ok(result) => println!("{:?}", result.is_vpn),
        Err(err) => println!("{} {}", err.kind(), err.retryable()),
    }
    let _ = [
        ErrorKind::BadRequest,
        ErrorKind::Unauthorized,
        ErrorKind::Forbidden,
        ErrorKind::RateLimited,
        ErrorKind::QuotaExceeded,
        ErrorKind::ServerError,
        ErrorKind::Network,
        ErrorKind::Io,
    ];

    let families = client.database().list().await?;
    let url = client.database().download_url("vpn_ip_extended_v1", DatabaseFormat::Mmdb).await?;
    let raw = client.database().download_bytes("cdn_ip_v1", DatabaseFormat::Csvgz).await?;
    let written = client
        .database()
        .download("vpn_ip_extended_v1", DatabaseFormat::Mmdb, "./vpn_ip.mmdb")
        .await?;

    let (dataset, build) = ("vpn_ip_extended_v1", "20261105.0t53s5");
    let path = format!("./{dataset}.mmdb");
    let options = vpndetection::DownloadOptions::new().build(build);
    let written =
        client.database().download_with(dataset, DatabaseFormat::Mmdb, &path, options).await?;

    result.is_hosting.unwrap_or(false);
    result.is_hosting.is_none();
    result.asn.as_deref().map(|asn| asn.r#type.is_none());
    result.cap_reached == Some(false);
    Ok(())
}

async fn oauth_snippet() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    let scope = DeviceAuthorizationOptions::new().scope("account.read apikeys.read apikeys.reveal");
    let device = client.oauth().device_authorization_with("your-client-id", scope).await?;
    println!("Open {} and enter {}", device.verification_uri, device.user_code);

    let token = client.oauth().poll_device_token("your-client-id", &device).await?;
    let refresh_token = token.refresh_token.clone().unwrap_or_default();
    let Some(apikey) = token.apikey else {
        return Err("no API key came back: none was picked, or it cannot be shown again".into());
    };
    let keyed = Client::builder().api_key(apikey).build()?;

    match client.oauth().revoke("your-client-id", &refresh_token).await {
        Err(OauthError::AccessDenied(_)) | Err(OauthError::ExpiredToken(_)) => {}
        _ => {}
    }
    Ok(())
}

async fn authorization_code_snippet(code: String) -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    let redirect_uri = "http://127.0.0.1:8765/callback";
    let pkce = client.oauth().create_pkce()?;

    let opts = AuthorizationUrlOptions::new().scope("apikeys.use").state("your-state");
    let url = client.oauth().authorization_url_with(
        "your-client-id",
        redirect_uri,
        &pkce.challenge,
        opts,
    )?;
    // Open url in the browser. Its redirect to redirect_uri carries code and state.
    let token = client
        .oauth()
        .exchange_authorization_code("your-client-id", &code, &pkce.verifier, redirect_uri)
        .await?;
    Ok(())
}

async fn register_snippet() -> Result<(), Box<dyn std::error::Error>> {
    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    let opts = RegisterOptions::new().client_name("Your App");
    let registration =
        client.oauth().register_with(&["http://127.0.0.1:8765/callback"], opts).await?;
    Ok(())
}

fn blocking_snippet() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Runtime::new()?;
    let client = Client::builder().api_key(std::env::var("VPNDETECTION_API_KEY")?).build()?;
    let result = runtime.block_on(client.lookup("45.83.91.1"))?;
    Ok(())
}
