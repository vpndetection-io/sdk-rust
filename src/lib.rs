//! The official Rust client library for the [VPNDetection](https://vpndetection.io)
//! API: anonymity detection covering VPNs, residential proxies, Tor nodes,
//! hosting servers, CDNs and relays.
//!
//! Start with a free API key, no card needed: create one in the
//! [console](https://app.vpndetection.io) and pass it to
//! [`ClientBuilder::api_key`]. A free key answers the core answer on its
//! organization's quota: `ip`, `is_bogon`, `is_vpn`, the Tor and relay members,
//! `is_anycast`, `hostname`, `location` to the country and `asn` without its
//! `type`. Past the quota, each lookup fails as [`ErrorKind::QuotaExceeded`]
//! until the quota resets. A paid plan answers more fields. A batch needs a
//! paid plan.
//!
//! ```no_run
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! use vpndetection::ErrorKind;
//!
//! let client = vpndetection::Client::builder()
//!     .api_key(std::env::var("VPNDETECTION_API_KEY")?)
//!     .build()?;
//!
//! match client.lookup("45.83.91.1").await {
//!     Ok(result) => println!("{:?}", result.is_vpn),
//!     // The organization's quota is spent: it lasts until the quota resets.
//!     Err(err) if err.kind() == ErrorKind::QuotaExceeded => println!("{err}"),
//!     Err(err) => return Err(err.into()),
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # A capped answer raises
//!
//! A spent quota is a 429 without `Retry-After`, which fails the call as
//! [`ErrorKind::QuotaExceeded`]. If an answer ever carries `cap_reached` true
//! (none does today), it fails the call too: [`Error::Capped`], whose
//! [`Error::kind`] is [`ErrorKind::QuotaExceeded`] and whose [`Error::result`]
//! is the answer. It is never retried, a cached one fails again on every hit, a
//! batch entry's value is it, and no option turns it off: catching it is the
//! one way to carry on. A bogon never raises it.
//!
//! # Absent is not false
//!
//! Every field beyond `ip` is an [`Option`], because your key decides which of
//! them the API sends. `None` means "not in your plan", which is a different
//! answer from `Some(false)`. Read the option itself wherever that matters, or
//! `unwrap_or(false)` when all you want to know is whether an address is
//! flagged. `is_vpn` and the network's `asn.type` are options too, so an answer
//! that leaves one out never reads `false` or `""` for it.
//!
//! # Async only
//!
//! Everything here is `async` on tokio, and there is no blocking facade.
//! `reqwest::blocking` builds its own runtime and PANICS when constructed inside
//! one, so a facade would fail for exactly the callers most likely to reach for
//! it. A caller with no runtime writes the three lines that make the cost
//! visible:
//!
//! ```no_run
//! # fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let runtime = tokio::runtime::Runtime::new()?;
//! let client = vpndetection::Client::builder()
//!     .api_key(std::env::var("VPNDETECTION_API_KEY")?)
//!     .build()?;
//! let result = runtime.block_on(client.lookup("45.83.91.1"))?;
//! # let _ = result;
//! # Ok(())
//! # }
//! ```

mod bogon;
mod bogons;
mod client;
mod database;
mod dates;
mod entitlement;
mod enums;
mod error;
mod flight;
mod generated;
mod held;
mod lookup;
pub mod middleware;
mod oauth;
mod objects;
mod transport;

// The unit tests reuse the integration suite's stub, loaded once for them all,
// which names this crate from outside.
#[cfg(test)]
extern crate self as vpndetection;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

// The generated models refer to themselves as `crate::models`, so this binding
// is what lets scripts/generate.sh drop their output in untouched.
pub(crate) use generated::models;

pub use bogon::is_bogon;
pub use client::{BatchOptions, Client, ClientBuilder, DEFAULT_BASE_URL, LookupOptions};
pub use database::{DatabaseApi, DownloadOptions};
pub use entitlement::{Entitlement, EntitlementApikey, EntitlementPlan, EntitlementUsage};
pub use error::{Error, ErrorKind};
pub use lookup::Lookup;
pub use oauth::{
    AuthorizationUrlOptions, ClientRegistration, DeviceAuthorization, DeviceAuthorizationOptions,
    OauthApi, OauthError, OauthErrorResponse, OauthMetadata, OauthOptions, Pkce, RegisterOptions,
    TokenResponse,
};

// The wire shapes, generated from the OpenAPI spec and re-exported so a consumer
// never has to name a private module. The format enum is named ONCE in the spec
// now, so `database.formats[0].format == DatabaseFormat::Mmdb` and the sample
// formats compare against the same type instead of a parallel one.
pub use generated::models::download::Outcome as DownloadOutcome;
pub use generated::models::ispproxy_detail::Confidence as IspproxyConfidence;
pub use generated::models::proxy_detail::Match as ProxyMatch;
pub use generated::models::{
    BotDetail, ClassDetail, Database, DatabaseFormatSize, DatabaseMetadata, DatabaseMetadataColumn,
    DatabaseVersion, DbChecksums, Download, IspproxyDetail, LookupResponse, ProxyDetail,
    PubproxyDetail, VpnDetail,
};
pub use generated::models::{DatabaseFormat, Standing};
// A lookup's `user_agent`, answered when the call sent one: the agent it names
// and the verdict on whether this address bears it out.
pub use generated::models::UserAgentVerdict;
pub use generated::models::user_agent_verdict::Verdict;
// `license_type` is a NULLABLE enum, and naming one in the spec makes
// openapi-python-client emit three identical enums unioned together - so it
// stays inline, and the generator hangs its type off the model's own module
// rather than emitting a file for it.
pub use generated::models::database::LicenseType;
