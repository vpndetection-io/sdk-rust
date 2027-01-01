//! What an API key is entitled to, and how much of it has been used.
//!
//! The generated entitlement models use `uuid::Uuid`. These public types keep
//! the two IDs as strings so a caller can pass them through unchanged.

use serde::{Deserialize, Serialize};

/// What an API key is entitled to, and what it has spent.
///
/// Everything here describes the key that asked: there is no way to enquire
/// about another organization, because the credential IS the question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entitlement {
    /// The organization the key belongs to.
    pub org_id: String,
    #[serde(deserialize_with = "crate::objects::object")]
    pub apikey: EntitlementApikey,
    #[serde(deserialize_with = "crate::objects::object")]
    pub plan: EntitlementPlan,
    #[serde(deserialize_with = "crate::objects::object")]
    pub usage: EntitlementUsage,
}

/// The credential itself.
///
/// The key is never echoed back - only its ID, which is what the console shows
/// and what you can act on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntitlementApikey {
    pub id: String,
    /// `None` for a key with no end date, which is the normal case.
    #[serde(deserialize_with = "crate::dates::option_date_time")]
    pub expires: Option<chrono::DateTime<chrono::FixedOffset>>,
    /// The source addresses this key may be used from. EMPTY means
    /// unrestricted, never "deny all".
    pub allowed_cidrs: Vec<String>,
}

/// The plan behind the key, and the field tier it buys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntitlementPlan {
    /// The plan the organization is on, as an identifier that is never renamed
    /// or reused, so compare against this and show `name`.
    pub key: String,
    /// The plan's name, as the site and console show it, and `Free` for the
    /// free plan. Show this rather than a name built from
    /// `key`: a plan's name can change, and its key never does.
    pub name: String,
    /// The field tier, which decides how much of a lookup answer comes back:
    /// `free`, `starter`, `scale` or `max`. What each tier answers is listed at
    /// <https://docs.vpndetection.io/api#what-each-plan-answers>. The text is
    /// kept as served, whatever it says.
    pub tier: String,
}

/// Consumption against the organization's quota, in the current window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntitlementUsage {
    /// Requests counted in the current window. The same number a lookup is
    /// gated on, and it can lag by a few seconds.
    pub requests: i64,
    /// What the plan includes. Zero on a plan that includes none.
    pub quota: i64,
    /// Where lookups stop: from this count on each is a 429 without
    /// `Retry-After`, until the quota resets. It is the quota itself, or with
    /// overage on, the quota and as much more as the overage cap pays for.
    /// `None` means nothing stops them, since overage is on without a cap, and
    /// is not the same as zero. Above the quota and below this, lookups are
    /// served and billed as overage.
    #[serde(deserialize_with = "Option::deserialize")]
    pub hard_limit: Option<i64>,
    /// When the current quota's window began.
    #[serde(deserialize_with = "crate::dates::date_time")]
    pub window_start: chrono::DateTime<chrono::FixedOffset>,
    /// When the quota next resets.
    #[serde(deserialize_with = "crate::dates::date_time")]
    pub window_end: chrono::DateTime<chrono::FixedOffset>,
}
