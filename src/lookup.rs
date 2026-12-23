use std::ops::Deref;

use serde::{Deserialize, Deserializer};

use crate::error::Error;
use crate::models::LookupResponse;

/// What a lookup answers.
///
/// An `Option` member is one your plan does not include. It never means "we
/// could not check", so `None` and `Some(false)` are genuinely different
/// answers: `None` is "not in your plan", `Some(false)` is "checked, and no".
/// This is the single most important semantic in the library, and it is why
/// every tier-gated flag is an `Option<bool>` rather than a `bool`. `is_vpn`
/// and the network's `asn.type` are options too: an answer that leaves either
/// out reads `None`, never `false` or `""`. An answer whose `cap_reached` is
/// true (none is today) is never returned: the call fails with
/// [`Error::Capped`], whose [`Error::result`] is it.
///
/// A detail object that is present but empty means the flag above it is false,
/// as does an empty `web` list.
/// A populated one always carries every one of its keys, empty values included.
///
/// The wire answer's fields are reachable straight off a `Lookup` through
/// [`Deref`], so `result.is_vpn` and `result.vpn` read as if they were its own,
/// and [`Lookup::answer`] is the wire object.
#[derive(Debug, Clone, PartialEq)]
pub struct Lookup {
    /// True for reserved space (private, loopback, documentation and the like),
    /// which this crate answers locally without a request. A served answer
    /// carries the API's own `is_bogon`, and this reads it.
    pub is_bogon: bool,

    /// The answer as it was served, with the wire's own optionality intact.
    pub answer: LookupResponse,
}

impl Lookup {
    pub(crate) fn served(answer: LookupResponse) -> Self {
        Self { is_bogon: answer.is_bogon.unwrap_or(false), answer }
    }
}

/// A [`Lookup`] as the cache and the requests in flight hold it, whether or not
/// its answer is a capped one: the answer is raised where it leaves the client,
/// so a cached capped answer raises again on every hit.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Served {
    pub(crate) lookup: Lookup,
}

impl Served {
    /// An answer computed here, such as a bogon's.
    pub(crate) fn new(lookup: Lookup) -> Self {
        Self { lookup }
    }

    pub(crate) fn from_value(wire: serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(wire)
    }

    /// The answer, or [`Error::Capped`] carrying it when `cap_reached` is true.
    pub(crate) fn raised(self) -> Result<Self, Error> {
        if self.lookup.answer.cap_reached == Some(true) {
            return Err(Error::Capped { result: Box::new(self.lookup) });
        }
        Ok(self)
    }
}

impl<'de> Deserialize<'de> for Served {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        LookupResponse::deserialize(deserializer).map(|answer| Self::new(Lookup::served(answer)))
    }
}

/// `result.is_vpn` rather than `result.answer.is_vpn`. `Lookup` adds one field
/// to the served answer and hides nothing, so the deref is a widening rather
/// than the inheritance `Deref` is usually cautioned against.
impl Deref for Lookup {
    type Target = LookupResponse;

    fn deref(&self) -> &LookupResponse {
        &self.answer
    }
}

/// Readers that treat "not in your plan" as false, for callers who only want to
/// know whether an address is flagged. Read the `Option` itself wherever absent
/// and false must be told apart, which is the whole reason they are options.
///
/// `result.is_hosting.unwrap_or(false)` says the same thing; these exist so a
/// long match arm does not have to. The README warns against either for a field
/// the key's plan may leave out.
impl Lookup {
    pub fn is_hosting_or_false(&self) -> bool {
        self.is_hosting.unwrap_or(false)
    }

    pub fn is_relay_or_false(&self) -> bool {
        self.is_relay.unwrap_or(false)
    }

    pub fn is_tor_or_false(&self) -> bool {
        self.is_tor.unwrap_or(false)
    }

    pub fn is_cdn_or_false(&self) -> bool {
        self.is_cdn.unwrap_or(false)
    }

    pub fn is_resproxy_or_false(&self) -> bool {
        self.is_resproxy.unwrap_or(false)
    }

    pub fn is_dcproxy_or_false(&self) -> bool {
        self.is_dcproxy.unwrap_or(false)
    }

    pub fn is_mobproxy_or_false(&self) -> bool {
        self.is_mobproxy.unwrap_or(false)
    }

    pub fn is_ispproxy_or_false(&self) -> bool {
        self.is_ispproxy.unwrap_or(false)
    }

    pub fn is_pubproxy_or_false(&self) -> bool {
        self.is_pubproxy.unwrap_or(false)
    }

    pub fn is_bot_or_false(&self) -> bool {
        self.is_bot.unwrap_or(false)
    }

    pub fn is_anycast_or_false(&self) -> bool {
        self.is_anycast.unwrap_or(false)
    }

    pub fn is_carrier_or_false(&self) -> bool {
        self.is_carrier.unwrap_or(false)
    }

    pub fn is_satellite_or_false(&self) -> bool {
        self.is_satellite.unwrap_or(false)
    }

    pub fn is_ssh_or_false(&self) -> bool {
        self.is_ssh.unwrap_or(false)
    }

    pub fn is_smtp_or_false(&self) -> bool {
        self.is_smtp.unwrap_or(false)
    }

    pub fn is_web_or_false(&self) -> bool {
        self.is_web.unwrap_or(false)
    }

    pub fn is_dns_resolver_or_false(&self) -> bool {
        self.is_dns_resolver.unwrap_or(false)
    }

    pub fn is_bittorrent_or_false(&self) -> bool {
        self.is_bittorrent.unwrap_or(false)
    }
}
