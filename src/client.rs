use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use indexmap::IndexMap;
use moka::future::Cache;
use serde::Deserialize;

use crate::bogon::{bogon_lookup, canonical, is_bogon, without_zone};
use crate::database::DatabaseApi;
use crate::entitlement::Entitlement;
use crate::error::{Error, ErrorKind};
use crate::flight::{Flights, restate};
use crate::lookup::{Lookup, Served};
use crate::models::{BatchLookupError, BatchLookupRequest};
use crate::oauth::{OauthApi, OauthError};
use crate::transport::{Transport, encode_path_segment};

/// The production API. Override it with [`ClientBuilder::base_url`].
pub const DEFAULT_BASE_URL: &str = "https://api.vpndetection.io";

const DEFAULT_CACHE_CAPACITY: u64 = 10_000;
const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(60 * 60);
/// The longest an answer marked `cap_reached` is cached. It can change as soon
/// as the organization's day, plan or cap does, so the client's TTL would keep
/// serving it long after; not caching it at all would send every repeat of a
/// busy address to the API. Each hit raises again, so a busy capped address
/// costs one request a minute, never one per call.
const REDUCED_ANSWER_TTL: Duration = Duration::from_secs(60);
const DEFAULT_CONCURRENCY: usize = 8;
const DEFAULT_RETRIES: u32 = 2;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
// The CLIENT bounds how long we wait for CONNECT and for the next BYTE, never the
// whole transfer: a total `.timeout()` on it would also cover a dataset's body, and
// a download that legitimately takes longer aborts however healthy the link is.
// The whole-request bound is set per API request instead (`DEFAULT_TIMEOUT`).
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_READ_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_BASE_DELAY: Duration = Duration::from_millis(250);
/// The longest `Retry-After` waited out as given, 2^31 - 1 ms. One past it reads
/// like a header that will not parse, a throttle all the same, so the call waits
/// its own backoff instead: a `Retry-After` of 2147484 held a call for 24.8 days,
/// and 9223372036854775807 or a year-9999 date for good (5.2.2, measured
/// 2026-09-25), with tokio clamping rather than refusing the sleep.
const MAX_RETRY_AFTER: Duration = Duration::from_millis(2_147_483_647);
/// The most addresses `POST /batch` takes in one call; a larger batch is sent
/// in chunks of this size.
const BATCH_MAX: usize = 1000;
/// The longest body `POST /batch` reads: a longer one is refused whole, with a
/// 413.
const BATCH_MAX_BYTES: usize = 3 * 1024 * 1024;
/// A batch's body before any address is in it.
const BATCH_ENVELOPE: &str = r#"{"ips":[],"user_agents":{}}"#;
/// The API's own words for text it cannot read as an address.
const NOT_AN_ADDRESS: &str = "not a valid IP address";

/// A client for the VPNDetection API.
///
/// Cloning is cheap and shares everything, including the cache and the
/// connection pool, so a clone per task is the intended way to use it across
/// one.
///
/// The cache is per instance and never global: two clients holding different API
/// keys are on different plans and entitled to different fields, so a shared
/// cache would serve one of them the other's shape.
#[derive(Debug, Clone)]
pub struct Client(Arc<Inner>);

struct Inner {
    transport: Transport,
    cache: Option<Cache<String, Served>>,
    /// The addresses with a request in flight, shared by a lookup and a batch.
    /// Only a client that caches shares them: without a cache every lookup is
    /// served, as [`ClientBuilder::no_cache`] promises.
    flights: Flights,
    concurrency: usize,
    retries: u32,
    timeout: Duration,
    /// When each cached answer expires, read by the tests that pin its life.
    #[cfg(test)]
    expiries: Arc<std::sync::Mutex<HashMap<String, Instant>>>,
}

// By hand, so a client printed into a log lists none of the addresses it has looked up, nor their
// answers: the cache's own `Debug` prints every entry.
impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inner")
            .field("transport", &self.transport)
            .field("cached", &self.cache.is_some())
            .field("concurrency", &self.concurrency)
            .field("retries", &self.retries)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// A client against production with every default. To authenticate, build
    /// it with [`ClientBuilder::api_key`] instead: a free key answers the core
    /// answer on its organization's quota, and a batch needs a paid plan.
    pub fn new() -> Result<Self, Error> {
        Self::builder().build()
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// Classifies one address.
    ///
    /// A bogon is answered locally and never reaches the network. Everything
    /// else is served, then cached for this client. Calls that miss the cache
    /// while a request for their address is in flight, a batch's included, await
    /// that request rather than sending their own. An IPv4-mapped address
    /// (`::ffff:8.8.8.8`) is the IPv4 address it carries: judged, sent and cached
    /// as that, so the answer names `8.8.8.8`. Any other IPv6 address is sent and
    /// cached as its RFC 5952 text, so `2A00:1450:0:0:0:0:0:1` and `2a00:1450::1`
    /// are one cache entry and one request. A bogon with an IPv6 zone
    /// (`fe80::1%eth0`, a link-local peer) is answered locally too, naming the
    /// text as passed.
    ///
    /// Text that is no IPv4 or IPv6 address, such as `myip`, `example.com` or an
    /// address with a port, is refused with nothing sent, as
    /// [`ErrorKind::BadRequest`] with no status. [`Client::my_ip`] is the call
    /// for your own address.
    ///
    /// A spent quota is a 429 without `Retry-After`, which fails the call as
    /// [`ErrorKind::QuotaExceeded`] and is never retried. An answer with
    /// `cap_reached` true (none is today) fails the call with [`Error::Capped`],
    /// never retried: its kind is [`ErrorKind::QuotaExceeded`] and
    /// [`Error::result`] is the answer, so a caller that catches it still has
    /// it. A cached one fails again on every hit.
    ///
    /// With [`LookupOptions::user_agent`], the answer is cached and shared on
    /// the address and that agent together: apart from the address's plain
    /// answer and from another agent's. A bogon's answer carries no `user_agent`.
    pub async fn lookup(&self, ip: &str) -> Result<Lookup, Error> {
        self.lookup_with(ip, LookupOptions::new()).await
    }

    /// [`Client::lookup`], with this call's own retry budget, timeout and user
    /// agent. A call that joins a request already in flight for the same address
    /// and agent takes that request's answer, sent under the options of the call
    /// that led it.
    pub async fn lookup_with(&self, ip: &str, opts: LookupOptions) -> Result<Lookup, Error> {
        self.lookup_served(ip, opts).await.map(|served| served.lookup)
    }

    /// [`Client::lookup_with`], for the middleware, which reads the answer as
    /// the call raises it.
    pub(crate) async fn lookup_served(
        &self,
        ip: &str,
        opts: LookupOptions,
    ) -> Result<Served, Error> {
        self.lookup_answered(ip, opts).await.and_then(Served::raised)
    }

    /// One address's answer as the cache and the flights hold it, a capped one
    /// included: it is raised where it leaves the client.
    async fn lookup_answered(&self, ip: &str, opts: LookupOptions) -> Result<Served, Error> {
        let timeout = self.call_timeout(opts.timeout)?;
        let retries = opts.retries.unwrap_or(self.0.retries);
        let carried = canonical(ip);
        let ip: &str = &carried;
        if is_bogon(ip) {
            return Ok(Served::new(bogon_lookup(ip)));
        }
        // The address is a path of its own on the API, so a few words are other calls there: `myip`
        // answers for the caller's own address. The error leaves the text out, since a visitor may
        // have written it.
        if without_zone(ip).parse::<IpAddr>().is_err() {
            return Err(Error::Config(NOT_AN_ADDRESS.to_owned()));
        }
        let agent = opts.agent();
        let Some(cache) = &self.0.cache else {
            return self.serve(ip, agent, retries, timeout).await;
        };
        let key = answer_key(ip, agent);
        let key: &str = &key;

        loop {
            if let Some(hit) = cache.get(key).await {
                return Ok(hit);
            }
            let (mut pilot, joined) = self.0.flights.board([key]);
            if let Some((_, flight)) = joined.into_iter().next() {
                match flight.await {
                    Ok(landed) => return restate(&landed),
                    // Its leader was dropped before the answer landed.
                    Err(_) => continue,
                }
            }
            // A request that landed between the miss above and boarding cached
            // its answer before leaving the board, so it is found here.
            let answer = match cache.get(key).await {
                Some(hit) => Ok(hit),
                None => {
                    let answer = self.serve(ip, agent, retries, timeout).await;
                    if let Ok(served) = &answer {
                        cache.insert(key.to_owned(), served.clone()).await;
                    }
                    answer
                }
            };
            pilot.land(key, &answer);
            return answer;
        }
    }

    async fn serve(
        &self,
        ip: &str,
        agent: Option<&str>,
        retries: u32,
        timeout: Duration,
    ) -> Result<Served, Error> {
        let path = format!("/{}", encode_path_segment(ip));
        let query = agent_query(agent);
        with_retry(retries, || self.0.transport.get_json(&path, &query, timeout)).await
    }

    /// Classifies the address this client is calling from.
    ///
    /// The same answer [`Client::lookup`] would give for that address, at the
    /// same cost against your quota. The address is the one our edge
    /// observed, so a call made through a proxy or a VPN reports the exit it
    /// left through - usually the point of asking.
    ///
    /// Deliberately NOT cached. The cache is keyed by address, and which
    /// address this is IS the question: a machine that moves between networks
    /// would otherwise be told where it used to be.
    pub async fn my_ip(&self) -> Result<Lookup, Error> {
        self.my_ip_with(LookupOptions::new()).await
    }

    /// [`Client::my_ip`], with this call's own retry budget, timeout and user
    /// agent. Uncached with an agent too.
    pub async fn my_ip_with(&self, opts: LookupOptions) -> Result<Lookup, Error> {
        let timeout = self.call_timeout(opts.timeout)?;
        let query = agent_query(opts.agent());
        let served: Served = with_retry(opts.retries.unwrap_or(self.0.retries), || {
            self.0.transport.get_json("/myip", &query, timeout)
        })
        .await?;
        served.raised().map(|served| served.lookup)
    }

    /// What this client's key is entitled to, and how much of it has been used.
    ///
    /// Named for what it answers rather than `me`, which sits one letter from
    /// [`Client::my_ip`] and means something quite different: one is which
    /// address you are calling FROM, the other is what the key you are calling
    /// WITH may spend.
    ///
    /// It answers for the key the client holds, so it needs one.
    ///
    /// Usage counts against your organization's quota, from `window_start` to
    /// `window_end`, and it is the same number a lookup is gated on. It can lag
    /// by a few seconds, because requests are counted in memory and flushed in
    /// aggregate.
    ///
    /// Deliberately NOT cached: the whole point is what has been spent, and a
    /// cached answer is a wrong one within seconds of the next request.
    pub async fn my_entitlement(&self) -> Result<Entitlement, Error> {
        self.my_entitlement_with(LookupOptions::new()).await
    }

    /// [`Client::my_entitlement`], with this call's own retry budget and timeout.
    /// A user agent is refused as a bad request: the entitlement classifies no
    /// address, so it has nothing to judge one against.
    pub async fn my_entitlement_with(&self, opts: LookupOptions) -> Result<Entitlement, Error> {
        let timeout = self.call_timeout(opts.timeout)?;
        if opts.agent().is_some() {
            return Err(Error::Config("my_entitlement takes no user agent".to_owned()));
        }
        with_retry(opts.retries.unwrap_or(self.0.retries), || {
            self.0.transport.get_json("/api/v1/entitlement", &[], timeout)
        })
        .await
    }

    /// Classifies many addresses in as few requests as possible.
    ///
    /// Bogons are answered locally and cached answers are reused, and an address
    /// with a request already in flight, a single lookup's or another batch's,
    /// awaits that request; everything else goes to `POST /batch` in chunks of up
    /// to 1000 addresses and 3 MB, with at most `concurrency` chunks in flight.
    /// An entry too long to fit a request is sent alone, and its error is the
    /// API's `413`. The answers are keyed by address
    /// rather than positional, so duplicates in the input collapse to a single
    /// entry and the caller never has to line two lists up. Keys are in the
    /// order the addresses were first seen. An address that fails carries its
    /// error as its value, so one bad entry cannot lose the rest of the answers:
    /// the API reports a per-entry failure with the status the single lookup
    /// would have answered, and a chunk that fails as a whole marks every
    /// address in it. `POST /batch` needs a paid plan: a free key's request of
    /// two or more addresses is a bad request (HTTP 402). A request of one
    /// address is answered as its lookup would be.
    ///
    /// With [`BatchOptions::user_agents`], each address named there is sent
    /// with its agent, and its answer cached and shared on the address and that
    /// agent together, as [`Client::lookup`]'s is. An address is sent and cached
    /// as `lookup` does, so one IPv6 address passed in several spellings is sent
    /// once and answered under each spelling as passed.
    pub async fn lookup_batch<I, S>(
        &self,
        ips: I,
        opts: BatchOptions,
    ) -> IndexMap<String, Result<Lookup, Error>>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        // An IPv4-mapped address is looked up as the IPv4 address it carries,
        // and any other IPv6 address as its RFC 5952 text, with the agent named
        // for the address as the caller passed it, once per pair, and its
        // answer keyed as the caller passed it.
        let asked = dedupe(ips);
        let mut pairs: HashMap<String, Pair> = HashMap::with_capacity(asked.len());
        let wire: Vec<String> = asked
            .iter()
            .map(|ip| {
                let agent = opts.agent_for(ip).map(str::to_owned);
                let ip = canonical(ip).into_owned();
                let key = answer_key(&ip, agent.as_deref()).into_owned();
                pairs.entry(key.clone()).or_insert(Pair { key: key.clone(), ip, agent });
                key
            })
            .collect();
        let unique = dedupe(&wire);
        let retries = opts.retries.unwrap_or(self.0.retries);
        let concurrency = opts.concurrency.unwrap_or(self.0.concurrency);
        let refused = match self.call_timeout(opts.timeout) {
            Err(err) => Some(err.message()),
            Ok(_) if concurrency == 0 => Some("concurrency must be at least 1".to_owned()),
            Ok(_) => None,
        };
        if let Some(message) = refused {
            return asked.into_iter().map(|ip| (ip, Err(Error::Config(message.clone())))).collect();
        }
        let timeout = opts.timeout.unwrap_or(self.0.timeout);

        let mut answers: HashMap<String, Result<Served, Error>> =
            HashMap::with_capacity(unique.len());
        let mut pending: Vec<String> = Vec::new();
        for ip in &unique {
            let address = &pairs[ip].ip;
            if is_bogon(address) {
                answers.insert(ip.clone(), Ok(Served::new(bogon_lookup(address))));
                continue;
            }
            if let Some(cache) = &self.0.cache {
                if let Some(hit) = cache.get(ip).await {
                    answers.insert(ip.clone(), Ok(hit));
                    continue;
                }
            }
            pending.push(ip.clone());
        }

        // Each address with a request in flight awaits it, and the rest are
        // boarded before any chunk is built, so a lookup arriving meanwhile
        // awaits this batch's answer in turn. A request that landed since the
        // cache was read above cached its answer first, so a led address is
        // looked up there once more before it is sent.
        let (mut pilot, joined) = match &self.0.cache {
            Some(_) => self.0.flights.board(pending.iter().map(String::as_str)),
            None => self.0.flights.board([]),
        };
        let mut send: Vec<Pair> = Vec::with_capacity(pending.len());
        for ip in pending {
            if joined.iter().any(|(joined_ip, _)| *joined_ip == ip) {
                continue;
            }
            if let Some(cache) = self.0.cache.as_ref().filter(|_| pilot.leads(&ip)) {
                if let Some(hit) = cache.get(&ip).await {
                    let hit = Ok(hit);
                    pilot.land(&ip, &hit);
                    answers.insert(ip, hit);
                    continue;
                }
            }
            send.push(pairs[&ip].clone());
        }

        // buffer_unordered completes out of order, so each chunk's answers are
        // gathered as they land and the map is assembled in input order at the
        // end, which is what keeps it insertion-ordered whatever order the
        // network answers in.
        let chunks = chunked(send);
        {
            let mut stream = futures_util::stream::iter(chunks)
                .map(|chunk| async move { self.lookup_chunk(chunk, retries, timeout).await })
                .buffer_unordered(concurrency);
            while let Some(chunk_answers) = stream.next().await {
                for (ip, answer) in chunk_answers {
                    pilot.land(&ip, &answer);
                    answers.insert(ip, answer);
                }
            }
        }
        drop(pilot);
        for (ip, flight) in joined {
            let answer = match flight.await {
                Ok(landed) => restate(&landed),
                // Its leader was dropped before the answer landed, so this one
                // goes alone, sharing whatever is in flight by then.
                Err(_) => {
                    let pair = &pairs[&ip];
                    let opts = LookupOptions {
                        retries: Some(retries),
                        timeout: Some(timeout),
                        user_agent: pair.agent.clone(),
                    };
                    self.lookup_answered(&pair.ip, opts).await
                }
            };
            answers.insert(ip, answer);
        }

        // Two spellings of one address share its answer: restated for all but
        // the last, which takes it.
        let mut uses: HashMap<&str, usize> = HashMap::with_capacity(wire.len());
        for ip in &wire {
            *uses.entry(ip.as_str()).or_default() += 1;
        }
        asked
            .into_iter()
            .zip(&wire)
            .map(|(ip, wire)| {
                let left = uses.get_mut(wire.as_str()).expect("every address is counted");
                *left -= 1;
                let answer = if *left == 0 {
                    answers.remove(wire).expect("every address is answered exactly once")
                } else {
                    restate(answers.get(wire).expect("every address is answered"))
                };
                (ip, answer.and_then(Served::raised).map(|served| served.lookup))
            })
            .collect()
    }

    /// One `POST /batch`, mapped back onto the pairs it was asked about, keyed
    /// by each pair's cache key. A chunk-level failure - the call refused, the
    /// transport failing, the retries exhausted - becomes every address's
    /// error, exactly as it would have been had each been looked up alone.
    /// `user_agents` goes only with a chunk where some address carries an agent,
    /// keyed by the address as `ips` sends it, and never as an empty map.
    async fn lookup_chunk(
        &self,
        chunk: Vec<Pair>,
        retries: u32,
        timeout: Duration,
    ) -> Vec<(String, Result<Served, Error>)> {
        let agents: HashMap<String, String> =
            chunk.iter().filter_map(|pair| Some((pair.ip.clone(), pair.agent.clone()?))).collect();
        let request = BatchLookupRequest {
            ips: chunk.iter().map(|pair| pair.ip.clone()).collect(),
            user_agents: (!agents.is_empty()).then_some(agents),
        };
        let answered: Result<BatchAnswer, Error> =
            with_retry(retries, || self.0.transport.post_json("/batch", &request, timeout)).await;
        let mut body = match answered {
            Ok(body) => body,
            Err(err) => {
                return chunk.into_iter().map(|pair| (pair.key, Err(err.restated()))).collect();
            }
        };
        let mut out = Vec::with_capacity(chunk.len());
        for Pair { key, ip, .. } in chunk {
            let answer = if let Some(served) = body.results.remove(&ip) {
                match Served::from_value(served) {
                    Ok(served) => {
                        if let Some(cache) = &self.0.cache {
                            cache.insert(key.clone(), served.clone()).await;
                        }
                        Ok(served)
                    }
                    Err(err) => Err(unreadable_entry(&err)),
                }
            } else if let Some(failed) = body.errors.remove(&ip) {
                match crate::objects::object::<_, BatchLookupError>(failed) {
                    Ok(failed) => Err(Error::from_entry(
                        u16::try_from(failed.status).unwrap_or(500),
                        &failed.error,
                    )),
                    Err(err) => Err(unreadable_entry(&err)),
                }
            } else {
                Err(Error::Api {
                    kind: ErrorKind::ServerError,
                    message: "the batch answer did not include this address".to_owned(),
                    status: 200,
                    retry_after: None,
                })
            };
            out.push((key, answer));
        }
        out
    }

    /// Whether an address is answered locally rather than served. Exposed here
    /// so the check is reachable from the client you already hold; the free
    /// [`crate::is_bogon`] is the same function.
    pub fn is_bogon(&self, ip: &str) -> bool {
        is_bogon(ip)
    }

    /// The licensed dataset downloads, for keys carrying the `db.download`
    /// scope.
    pub fn database(&self) -> DatabaseApi<'_> {
        DatabaseApi::new(self)
    }

    /// Signing a person in with OAuth: the device flow, so a program on their
    /// own machine can be handed one of their API keys, or the authorization
    /// code flow, for an app that can take a browser redirect. These requests
    /// never carry this client's API key.
    pub fn oauth(&self) -> OauthApi<'_> {
        OauthApi::new(self)
    }

    pub(crate) fn transport(&self) -> &Transport {
        &self.0.transport
    }

    pub(crate) fn retries(&self) -> u32 {
        self.0.retries
    }

    pub(crate) fn timeout(&self) -> Duration {
        self.0.timeout
    }

    /// One call's timeout: its own, else the client's. Zero is refused here, before
    /// a bogon or a cache hit could answer without a request to fail, since no
    /// attempt can meet it: accepted, it failed every call as a retried network
    /// error after ~750 ms of backoff (5.2.2, measured 2026-09-25). `build`
    /// refuses the client's own zero. `Duration::MAX` needs no refusal, since
    /// tokio clamps a deadline past its reach rather than failing.
    pub(crate) fn call_timeout(&self, per_call: Option<Duration>) -> Result<Duration, Error> {
        match per_call {
            Some(timeout) if timeout.is_zero() => {
                Err(Error::Config("timeout must be positive".to_owned()))
            }
            Some(timeout) => Ok(timeout),
            None => Ok(self.0.timeout),
        }
    }
}

/// Builds a [`Client`]. With nothing set it queries production. Create a free
/// API key in the console at <https://app.vpndetection.io> and pass it to
/// [`ClientBuilder::api_key`].
#[derive(Default)]
pub struct ClientBuilder {
    api_key: Option<String>,
    base_url: Option<String>,
    cache_capacity: Option<u64>,
    cache_ttl: Option<Duration>,
    cache_off: bool,
    concurrency: Option<usize>,
    retries: Option<u32>,
    timeout: Option<Duration>,
    http_client: Option<reqwest::Client>,
}

/// A base URL as the builder prints or quotes it: one holding an `@` may hold a
/// password, and may not even parse, so none of it is shown.
fn shown(base_url: &str) -> &str {
    if base_url.contains('@') { "[set]" } else { base_url }
}

/// Whether an `@` sits past the host, where a password holding a raw `/`, `?` or
/// `#` puts one: `https://alice:123/456@api.vpndetection.io` names the host
/// `alice`, and the key would go there. Any such `@` counts, a path's own too,
/// since `alice:12/3/@gateway` reads like one. Read from the text, since parsing
/// drops a segment that a later `..` removes.
fn splits_a_login(base_url: &str) -> bool {
    // As a URL parser reads it: tabs and newlines dropped, and any run of either
    // slash after the scheme.
    let url = base_url.replace(['\t', '\n', '\r'], "");
    let Some((_, rest)) = url.split_once(':') else { return false };
    let rest = rest.trim_start_matches(['/', '\\']);
    rest.find(['/', '\\', '?', '#']).is_some_and(|host_end| rest[host_end..].contains('@'))
}

// By hand, so a setup printed into a log never shows the key, or a password in
// the base URL.
impl std::fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("api_key", &self.api_key.as_ref().map(|_| "[redacted]"))
            .field("base_url", &self.base_url.as_deref().map(shown))
            .field("cache_capacity", &self.cache_capacity)
            .field("cache_ttl", &self.cache_ttl)
            .field("cache_off", &self.cache_off)
            .field("concurrency", &self.concurrency)
            .field("retries", &self.retries)
            .field("timeout", &self.timeout)
            .field("http_client", &self.http_client)
            .finish()
    }
}

impl ClientBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Authenticates as the key's organization. Which fields a lookup answers
    /// with, and its quota, follow the key's plan: a free key answers the core
    /// answer, and a paid plan answers more fields.
    pub fn api_key(mut self, key: impl Into<String>) -> Self {
        self.api_key = Some(key.into());
        self
    }

    /// Points the client at a different deployment of the API.
    ///
    /// A user and password written into it are sent as Basic auth where no API
    /// key is set. With a key, the key is sent and they are left off the lookups
    /// and database calls: a request carries one `Authorization` header. A `/`,
    /// `?` or `#` in that password is written percent-encoded. Written as it is,
    /// it ends the host early, so [`ClientBuilder::build`] refuses a bare `@`
    /// past the host: one that belongs in a path is written `%40`.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Sizes the per-client answer cache. Defaults are 10000 addresses and a one
    /// hour TTL.
    pub fn cache(mut self, capacity: u64, ttl: Duration) -> Self {
        self.cache_capacity = Some(capacity);
        self.cache_ttl = Some(ttl);
        self.cache_off = false;
        self
    }

    /// Turns caching off, so every lookup of a non-bogon address is served.
    pub fn no_cache(mut self) -> Self {
        self.cache_off = true;
        self
    }

    /// How many requests a batch keeps in flight. Default 8.
    pub fn concurrency(mut self, n: usize) -> Self {
        self.concurrency = Some(n);
        self
    }

    /// How many further attempts a transient failure gets. Default 2.
    pub fn retries(mut self, n: u32) -> Self {
        self.retries = Some(n);
        self
    }

    /// How long one attempt at an API request may take, from connecting to the
    /// last byte of the answer. Default 30 seconds.
    ///
    /// Per ATTEMPT, so a call that is retried can take longer in total. A
    /// dataset transfer is exempt: a download runs for as long as the file
    /// takes, and only a connection that stops moving fails it. A request that
    /// runs out of time is an [`Error::Network`], which is retryable.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// The HTTP client to send with, for a custom transport or proxy. Without
    /// one the SDK builds a client that gives up on a connection after 10
    /// seconds and on a read that stalls for 30.
    ///
    /// Each API request's deadline is still [`ClientBuilder::timeout`], which
    /// takes precedence over a total timeout configured on this client. That
    /// one does still apply to a dataset transfer, so leave it unset unless you
    /// mean to cap how large a download can be.
    ///
    /// **Build it with [`reqwest::redirect::Policy::none`].** reqwest follows
    /// redirects by default and its policy is a client-level setting with no
    /// per-request override, so a following client would chase the download
    /// endpoint's 302 into object storage instead of handing back the link.
    /// [`DatabaseApi::download_url`] refuses rather than downloading, but only
    /// after the request has been spent.
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http_client = Some(client);
        self
    }

    pub fn build(self) -> Result<Client, Error> {
        let base_url = self.base_url.unwrap_or_else(|| DEFAULT_BASE_URL.to_owned());
        if splits_a_login(&base_url) {
            // Without the URL: what reads as its path may be half a password.
            return Err(Error::Config(
                "base url has an @ past its host: write it as %40 in a path, and \
                 percent-encode a /, ? or # in a password"
                    .to_owned(),
            ));
        }
        let parsed = reqwest::Url::parse(&base_url)
            .map_err(|e| Error::Config(format!("base url {:?}: {e}", shown(&base_url))))?;
        if !parsed.has_host() {
            let url = shown(&base_url);
            return Err(Error::Config(format!("base url {url:?} needs a scheme and a host")));
        }
        let concurrency = self.concurrency.unwrap_or(DEFAULT_CONCURRENCY);
        if concurrency == 0 {
            return Err(Error::Config("concurrency must be at least 1".to_owned()));
        }
        let capacity = self.cache_capacity.unwrap_or(DEFAULT_CACHE_CAPACITY);
        let ttl = self.cache_ttl.unwrap_or(DEFAULT_CACHE_TTL);
        if capacity == 0 {
            return Err(Error::Config("cache capacity must be at least 1".to_owned()));
        }
        if ttl.is_zero() {
            return Err(Error::Config("cache ttl must be positive".to_owned()));
        }
        let timeout = self.timeout.unwrap_or(DEFAULT_TIMEOUT);
        if timeout.is_zero() {
            return Err(Error::Config("timeout must be positive".to_owned()));
        }

        let api_key = self.api_key.map(|key| key.trim().to_owned()).filter(|key| !key.is_empty());
        // Refused here rather than at the first request, where reqwest failed
        // every call as a retried network error with nothing sent (5.9.0). The
        // message names the key's fault and never the key.
        if api_key.as_deref().is_some_and(|key| key.chars().any(char::is_control)) {
            return Err(Error::Config("the API key holds a control character".to_owned()));
        }
        // From the key's bytes: a `String` header value takes visible ASCII
        // alone, so a key holding `é` or `中` failed every call as a retried
        // network error with nothing sent. The bytes go out as UTF-8.
        let authorization = api_key
            .map(|key| {
                let mut value =
                    reqwest::header::HeaderValue::from_bytes(format!("Bearer {key}").as_bytes())
                        .map_err(|_| {
                            Error::Config(
                                "the API key holds a character a header cannot carry".to_owned(),
                            )
                        })?;
                value.set_sensitive(true);
                Ok::<_, Error>(value)
            })
            .transpose()?;

        let http = match self.http_client {
            Some(client) => client,
            None => reqwest::Client::builder()
                .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
                .read_timeout(DEFAULT_READ_TIMEOUT)
                .user_agent(concat!("vpndetection-rust/", env!("CARGO_PKG_VERSION")))
                // The download endpoint answers 302 to object storage and the
                // dataset behind it runs to gigabytes, so the link is the answer
                // and following it is never what a caller wants.
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        };

        let life = AnswerLife {
            ttl,
            #[cfg(test)]
            expiries: Arc::default(),
        };
        #[cfg(test)]
        let expiries = Arc::clone(&life.expiries);
        Ok(Client(Arc::new(Inner {
            transport: Transport::new(
                http,
                base_url.trim_end_matches('/').to_owned(),
                authorization,
            ),
            cache: (!self.cache_off)
                .then(|| Cache::builder().max_capacity(capacity).expire_after(life).build()),
            flights: Flights::default(),
            concurrency,
            retries: self.retries.unwrap_or(DEFAULT_RETRIES),
            timeout,
            #[cfg(test)]
            expiries,
        })))
    }
}

/// A batch answer whose entries are read one at a time, so an entry this
/// version cannot read fails only its own address. Both maps must be objects,
/// or the chunk is an answer the call cannot read and is retried whole. Through
/// 5.9.5 one unreadable entry failed every address in its chunk, retried.
#[derive(Deserialize)]
struct BatchAnswer {
    results: HashMap<String, serde_json::Value>,
    errors: HashMap<String, serde_json::Value>,
}

/// An entry of a readable batch answer that is no answer for its address: the
/// server error a 2xx the call cannot read is, carrying 200 as an address the
/// answer left out does. Neither message holds the address, which the result
/// is keyed by and a visitor may have written.
fn unreadable_entry(err: &serde_json::Error) -> Error {
    Error::Api {
        kind: ErrorKind::ServerError,
        message: format!("could not decode the batch answer for this address: {err}"),
        status: 200,
        retry_after: None,
    }
}

/// One address a batch sends, with the agent it is sent with, and the key its
/// answer is cached and shared under.
#[derive(Clone)]
struct Pair {
    key: String,
    ip: String,
    agent: Option<String>,
}

/// A batch's chunks of at most [`BATCH_MAX`] pairs and [`BATCH_MAX_BYTES`] of
/// body, none holding one address twice, since a request keys `user_agents` by
/// address: `8.8.8.8` and `::ffff:8.8.8.8` passed with different agents go in
/// two. A pair too long for any body goes alone. Each pair takes the first chunk
/// with room for it.
fn chunked(send: Vec<Pair>) -> Vec<Vec<Pair>> {
    let mut chunks: Vec<(Vec<Pair>, HashSet<String>, usize)> = Vec::new();
    for pair in send {
        let size = entry_len(&pair);
        let at = match chunks.iter().position(|(chunk, held, bytes)| {
            chunk.len() < BATCH_MAX && bytes + size <= BATCH_MAX_BYTES && !held.contains(&pair.ip)
        }) {
            Some(at) => at,
            None => {
                chunks.push((Vec::new(), HashSet::new(), BATCH_ENVELOPE.len()));
                chunks.len() - 1
            }
        };
        let (chunk, held, bytes) = &mut chunks[at];
        held.insert(pair.ip.clone());
        *bytes += size;
        chunk.push(pair);
    }
    chunks.into_iter().map(|(chunk, ..)| chunk).collect()
}

/// The most a pair adds to a request's body: its address in `ips` and, with an
/// agent, the address again beside it in `user_agents`, with their separators.
fn entry_len(pair: &Pair) -> usize {
    let ip = json_len(&pair.ip);
    match &pair.agent {
        None => ip + 1,
        Some(agent) => ip + 1 + ip + 1 + json_len(agent) + 1,
    }
}

/// How long `text` is as a JSON string, quotes and escapes counted, without
/// building it.
fn json_len(text: &str) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    // Neither a string nor this writer can fail.
    let _ = serde_json::to_writer(&mut count, text);
    count.0
}

/// What an answer is cached and shared under: its address, or with a user
/// agent the pair, since that answer carries the agent's verdict. The pair is
/// length-prefixed, so no address and agent spell another pair's key.
fn answer_key<'a>(ip: &'a str, agent: Option<&str>) -> Cow<'a, str> {
    match agent {
        None if !ip.contains('\0') => Cow::Borrowed(ip),
        _ => Cow::Owned(format!("{}\0{ip}\0{}", ip.len(), agent.unwrap_or_default())),
    }
}

/// The `user_agent` query parameter, absent for no agent: the API reads
/// `user_agent=` as none too, but a request without it is the plain one.
fn agent_query(agent: Option<&str>) -> Vec<(&'static str, &str)> {
    agent.map(|agent| ("user_agent", agent)).into_iter().collect()
}

/// One call's overrides for [`Client::lookup_with`], [`Client::my_ip_with`] and
/// [`Client::my_entitlement_with`].
#[derive(Debug, Clone, Default)]
pub struct LookupOptions {
    retries: Option<u32>,
    timeout: Option<Duration>,
    user_agent: Option<String>,
}

impl LookupOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the client's retry count for this call.
    pub fn retries(mut self, n: u32) -> Self {
        self.retries = Some(n);
        self
    }

    /// Overrides [`ClientBuilder::timeout`] for this call, still per attempt.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sends the `User-Agent` header of the request you are deciding on with
    /// this lookup. On a plan that answers it, the answer then carries
    /// `user_agent`: the agent it names, and whether this address bears that out
    /// (`verified` for a real Googlebot, `spoofed` for one posing as it). A free
    /// key's answer carries none. An empty agent is none; a long one is sent
    /// whole, and the API reads its first 1024 bytes.
    /// [`Client::my_entitlement_with`] refuses one as a bad request.
    pub fn user_agent(mut self, agent: impl Into<String>) -> Self {
        self.user_agent = Some(agent.into());
        self
    }

    fn agent(&self) -> Option<&str> {
        self.user_agent.as_deref().filter(|agent| !agent.is_empty())
    }
}

/// One batch's overrides for [`Client::lookup_batch`].
///
/// `concurrency` lives here and not on [`LookupOptions`], so passing it to a
/// single lookup does not compile rather than being accepted and ignored.
#[derive(Debug, Clone, Default)]
pub struct BatchOptions {
    retries: Option<u32>,
    concurrency: Option<usize>,
    timeout: Option<Duration>,
    user_agents: Option<HashMap<String, String>>,
}

impl BatchOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the client's retry count for every address in this batch.
    pub fn retries(mut self, n: u32) -> Self {
        self.retries = Some(n);
        self
    }

    /// Overrides the client's in-flight request limit for this batch, so one
    /// large batch does not need a second client to widen it. Zero refuses the
    /// whole batch as a bad request before any request is sent.
    pub fn concurrency(mut self, n: usize) -> Self {
        self.concurrency = Some(n);
        self
    }

    /// Overrides [`ClientBuilder::timeout`] for each attempt at each chunk of
    /// this batch.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sends each address's `User-Agent` with this batch, keyed by the address
    /// exactly as you pass it to [`Client::lookup_batch`], as
    /// [`LookupOptions::user_agent`] sends one with a lookup. An empty agent is
    /// none, and an address it does not name is sent without one.
    pub fn user_agents<I, K, V>(mut self, agents: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        self.user_agents =
            Some(agents.into_iter().map(|(ip, agent)| (ip.into(), agent.into())).collect());
        self
    }

    /// The agent sent with `ip`, as the caller passed it.
    fn agent_for(&self, ip: &str) -> Option<&str> {
        self.user_agents.as_ref()?.get(ip).map(String::as_str).filter(|agent| !agent.is_empty())
    }
}

/// Backs off exponentially, except that a server-supplied `Retry-After` wins
/// over the schedule, up to [`MAX_RETRY_AFTER`]. A 429 WITHOUT that header is a spent quota rather than
/// a throttle and is not retried at all, which [`Error::retryable`] decides.
pub(crate) async fn with_retry<T, E, F, Fut>(retries: u32, mut attempt: F) -> Result<T, E>
where
    E: Retry,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut delay = RETRY_BASE_DELAY;
    let mut remaining = retries;
    loop {
        match attempt().await {
            Ok(value) => return Ok(value),
            Err(err) if remaining == 0 || !err.retryable() => return Err(err),
            Err(err) => {
                let wait = err.retry_after().filter(|wait| *wait <= MAX_RETRY_AFTER);
                tokio::time::sleep(wait.unwrap_or(delay)).await;
                delay = delay.saturating_mul(2);
                remaining -= 1;
            }
        }
    }
}

/// What [`with_retry`] asks of a failure, so the OAuth calls retry by the same
/// rules without folding their refusals into [`Error`].
pub(crate) trait Retry {
    fn retryable(&self) -> bool;
    fn retry_after(&self) -> Option<Duration>;
}

impl Retry for Error {
    fn retryable(&self) -> bool {
        Error::retryable(self)
    }

    fn retry_after(&self) -> Option<Duration> {
        Error::retry_after(self)
    }
}

impl Retry for OauthError {
    fn retryable(&self) -> bool {
        OauthError::retryable(self)
    }

    fn retry_after(&self) -> Option<Duration> {
        OauthError::retry_after(self)
    }
}

/// How long a cached answer lives: the client's TTL, or [`REDUCED_ANSWER_TTL`]
/// when that is shorter and the answer is marked `cap_reached`. One policy for
/// the cache, so a batch's entries live as a lookup's do.
struct AnswerLife {
    ttl: Duration,
    #[cfg(test)]
    expiries: Arc<std::sync::Mutex<HashMap<String, Instant>>>,
}

impl AnswerLife {
    fn of(&self, answer: &Served) -> Duration {
        let answer = &answer.lookup;
        let reduced = answer.cap_reached == Some(true);
        if reduced { self.ttl.min(REDUCED_ANSWER_TTL) } else { self.ttl }
    }
}

impl moka::Expiry<String, Served> for AnswerLife {
    #[cfg_attr(not(test), allow(unused_variables))]
    fn expire_after_create(&self, ip: &String, answer: &Served, at: Instant) -> Option<Duration> {
        let life = self.of(answer);
        #[cfg(test)]
        self.expiries.lock().unwrap().insert(ip.clone(), at + life);
        Some(life)
    }

    /// A replaced answer lives as long as the new one may, never on the old
    /// one's remaining time.
    fn expire_after_update(
        &self,
        ip: &String,
        answer: &Served,
        at: Instant,
        _remaining: Option<Duration>,
    ) -> Option<Duration> {
        self.expire_after_create(ip, answer, at)
    }
}

fn dedupe<I, S>(ips: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut seen = std::collections::HashSet::new();
    ips.into_iter().map(|ip| ip.as_ref().to_owned()).filter(|ip| seen.insert(ip.clone())).collect()
}

#[cfg(test)]
mod tests;
