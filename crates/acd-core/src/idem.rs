use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;
use std::time::{Duration, Instant};

use acd_protocol::CommandResult;
use tokio::sync::watch;

/// What the caller should do with a command (spec §7.4).
pub enum Begin {
    /// No entry exists: run the command, then call `finish`.
    Run,
    /// The same command is running: wait for its result.
    Wait(watch::Receiver<Option<CommandResult>>),
    /// The command already finished: return the cached result.
    Done(CommandResult),
    /// The id was reused with a different payload.
    Mismatch,
    /// The table is full; nothing was reserved.
    Full,
}

enum State {
    Pending(watch::Sender<Option<CommandResult>>),
    Done { result: CommandResult, at: Instant },
}

struct Entry {
    hash: [u8; 32],
    /// Who the entry is charged to. The peer chooses its `client.id`, so a
    /// quota keyed by it alone can be dodged by changing it.
    origin: Origin,
    state: State,
}

/// Where a connection comes from, as far as the daemon can prove it: the
/// local socket, or the source address of a TLS connection. Unlike
/// `client.id`, a peer cannot choose it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    Local,
    Net(IpAddr),
}

impl Origin {
    /// An IPv4-mapped IPv6 address counts as the IPv4 address.
    pub fn net(ip: IpAddr) -> Self {
        Origin::Net(ip.to_canonical())
    }
}

/// Default bound on reservations plus cached results.
pub const IDEM_CAPACITY: usize = 16 * 1024;

/// One `client.id` may hold at most this fraction (1/n) of the table.
pub const IDEM_CLIENT_SHARE_DIVISOR: usize = 4;

/// One network source address may hold at most this fraction (1/n) of the
/// table, whatever `client.id`s it uses.
pub const IDEM_SOURCE_SHARE_DIVISOR: usize = 8;

/// The local socket has its own fixed quota (1/n of the table), carved out of
/// the share network sources can reach, so no remote peer can take it.
pub const IDEM_LOCAL_SHARE_DIVISOR: usize = 4;

/// At most this many distinct `client.id`s may hold entries from one source.
pub const IDEM_CLIENT_IDS_PER_SOURCE: usize = 8;

/// Bounds on the table. A new entry must fit under every one of them.
#[derive(Clone, Copy, Debug)]
pub struct IdemLimits {
    /// Daemon-wide backstop.
    pub capacity: usize,
    /// Entries all network sources together may hold.
    pub network: usize,
    /// Entries the local socket may hold.
    pub local: usize,
    /// Entries one `client.id` may hold.
    pub per_client: usize,
    /// Entries one network source address may hold.
    pub per_source: usize,
    /// Distinct `client.id`s one network source may hold entries under.
    pub client_ids_per_source: usize,
}

impl Default for IdemLimits {
    fn default() -> Self {
        let local = IDEM_CAPACITY / IDEM_LOCAL_SHARE_DIVISOR;
        Self {
            capacity: IDEM_CAPACITY,
            network: IDEM_CAPACITY - local,
            local,
            per_client: IDEM_CAPACITY / IDEM_CLIENT_SHARE_DIVISOR,
            per_source: IDEM_CAPACITY / IDEM_SOURCE_SHARE_DIVISOR,
            client_ids_per_source: IDEM_CLIENT_IDS_PER_SOURCE,
        }
    }
}

/// Reservations (commands running) and cached results (commands that
/// delivered). Only a delivered command is ever stored, and a stored entry is
/// never evicted before its TTL: dropping it would let a replay deliver twice.
/// When a quota is reached the new command is refused instead.
pub struct IdemCache {
    ttl: Duration,
    limits: IdemLimits,
    entries: HashMap<(String, String), Entry>,
    /// Finished entries by age, so expiry visits only what has expired.
    done: BTreeSet<(Instant, (String, String))>,
    /// Entries held per `client.id`, and per origin. A count of zero is removed.
    clients: HashMap<String, usize>,
    origins: HashMap<Origin, OriginUse>,
}

#[derive(Default)]
struct OriginUse {
    entries: usize,
    clients: HashMap<String, usize>,
}

fn uncount(counts: &mut HashMap<String, usize>, client: &str) {
    if let Some(n) = counts.get_mut(client) {
        *n -= 1;
        if *n == 0 { counts.remove(client); }
    }
}

impl IdemCache {
    pub fn new(ttl: Duration) -> Self {
        Self::with_limits(ttl, IdemLimits::default())
    }

    /// Reservations plus cached results (leak checks).
    #[cfg(any(test, feature = "testing"))]
    pub fn entry_count(&self) -> usize { self.entries.len() }

    /// A cache holding at most `capacity` entries and no other bound.
    pub fn with_capacity(ttl: Duration, capacity: usize) -> Self {
        Self::with_limits(
            ttl,
            IdemLimits {
                capacity,
                network: capacity,
                local: capacity,
                per_client: capacity,
                per_source: capacity,
                client_ids_per_source: usize::MAX,
            },
        )
    }

    pub fn with_limits(ttl: Duration, limits: IdemLimits) -> Self {
        Self {
            ttl,
            limits,
            entries: HashMap::new(),
            done: BTreeSet::new(),
            clients: HashMap::new(),
            origins: HashMap::new(),
        }
    }

    /// Adds an entry under a free key. Every insert and removal goes through
    /// `insert` and `remove`, which keep the counts and `done` exact.
    fn insert(&mut self, key: (String, String), e: Entry) {
        *self.clients.entry(key.0.clone()).or_default() += 1;
        let origin = self.origins.entry(e.origin).or_default();
        origin.entries += 1;
        *origin.clients.entry(key.0.clone()).or_default() += 1;
        if let State::Done { at, .. } = &e.state { self.done.insert((*at, key.clone())); }
        self.entries.insert(key, e);
    }

    fn remove(&mut self, key: &(String, String)) -> Option<Entry> {
        let e = self.entries.remove(key)?;
        uncount(&mut self.clients, &key.0);
        if let Some(origin) = self.origins.get_mut(&e.origin) {
            origin.entries -= 1;
            uncount(&mut origin.clients, &key.0);
            if origin.entries == 0 { self.origins.remove(&e.origin); }
        }
        if let State::Done { at, .. } = &e.state { self.done.remove(&(*at, key.clone())); }
        Some(e)
    }

    /// `begin_from` for the local socket.
    pub fn begin(&mut self, client: &str, id: &str, hash: [u8; 32], now: Instant) -> Begin {
        self.begin_from(client, Origin::Local, id, hash, now)
    }

    pub fn begin_from(&mut self, client: &str, origin: Origin, id: &str, hash: [u8; 32], now: Instant) -> Begin {
        while self.done.first().is_some_and(|(at, _)| now.duration_since(*at) >= self.ttl) {
            if let Some((_, key)) = self.done.pop_first() { self.remove(&key); }
        }
        let key = (client.to_string(), id.to_string());
        if let Some(e) = self.entries.get(&key) {
            if e.hash != hash { return Begin::Mismatch; }
            return match &e.state {
                State::Pending(tx) => Begin::Wait(tx.subscribe()),
                State::Done { result, .. } => Begin::Done(result.clone()),
            };
        }
        if !self.admits(client, origin) { return Begin::Full; }
        let (tx, _rx) = watch::channel(None);
        self.insert(key, Entry { hash, origin, state: State::Pending(tx) });
        Begin::Run
    }

    /// Whether `(client, id)` is held by a command with a different payload and
    /// has not expired. Reserves nothing: a command that takes no entry (it is
    /// safe to run twice) still must not reuse the id of one that did.
    pub fn conflicts(&self, client: &str, id: &str, hash: [u8; 32], now: Instant) -> bool {
        self.entries.get(&(client.to_string(), id.to_string())).is_some_and(|e| {
            e.hash != hash
                && match &e.state {
                    State::Done { at, .. } => now.duration_since(*at) < self.ttl,
                    State::Pending(_) => true,
                }
        })
    }

    /// Whether a new entry for `client` from `origin` fits under every bound.
    fn admits(&self, client: &str, origin: Origin) -> bool {
        let l = &self.limits;
        if self.entries.len() >= l.capacity { return false; }
        if self.clients.get(client).copied().unwrap_or(0) >= l.per_client { return false; }
        let held = |o: &Origin| self.origins.get(o).map_or(0, |u| u.entries);
        match origin {
            Origin::Local => held(&origin) < l.local,
            Origin::Net(_) => {
                let ids = self.origins.get(&origin).map(|u| &u.clients);
                self.entries.len() - held(&Origin::Local) < l.network
                    && held(&origin) < l.per_source
                    && (ids.is_some_and(|ids| ids.contains_key(client))
                        || ids.map_or(0, HashMap::len) < l.client_ids_per_source)
            }
        }
    }

    pub fn finish(&mut self, client: &str, id: &str, result: CommandResult, cacheable: bool, now: Instant) {
        let key = (client.to_string(), id.to_string());
        let Some(e) = self.remove(&key) else { return };
        let (hash, origin) = (e.hash, e.origin);
        if let State::Pending(tx) = e.state {
            let _ = tx.send(Some(result.clone()));
        }
        if cacheable {
            self.insert(key, Entry { hash, origin, state: State::Done { result, at: now } });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Recounts every entry and compares: a count that drifts would admit past
    /// a quota or refuse for good.
    fn check(c: &IdemCache) {
        let (mut done, mut clients) = (BTreeSet::new(), HashMap::<String, usize>::new());
        let mut origins = HashMap::<Origin, HashMap<String, usize>>::new();
        for (k, e) in &c.entries {
            *clients.entry(k.0.clone()).or_default() += 1;
            *origins.entry(e.origin).or_default().entry(k.0.clone()).or_default() += 1;
            if let State::Done { at, .. } = &e.state { done.insert((*at, k.clone())); }
        }
        assert_eq!(c.done, done);
        assert_eq!(c.clients, clients);
        assert_eq!(c.origins.len(), origins.len());
        for (o, ids) in &origins {
            assert_eq!(c.origins[o].entries, ids.values().sum::<usize>());
            assert_eq!(&c.origins[o].clients, ids);
        }
    }

    #[test]
    fn a_zero_client_quota_admits_nobody() {
        let limits = IdemLimits { per_client: 0, ..IdemLimits::default() };
        let mut c = IdemCache::with_limits(Duration::from_secs(10), limits);
        assert!(matches!(c.begin("new", "1", [0; 32], Instant::now()), Begin::Full));
    }

    #[test]
    fn counts_match_the_entries_through_refusal_repeat_finish_and_expiry() {
        let ttl = Duration::from_secs(10);
        let limits = IdemLimits { capacity: 12, network: 8, local: 4, per_client: 4, per_source: 5, client_ids_per_source: 2 };
        let mut c = IdemCache::with_limits(ttl, limits);
        let t0 = Instant::now();
        let mut x = 1u32;
        for step in 0..20_000u64 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let r = (x >> 8) as usize;
            // Mostly forward, sometimes back: `now` is the caller's.
            let now = t0 + Duration::from_millis(step * 200 + (r % 5) as u64 * 900);
            let (client, id) = (format!("c{}", r % 4), format!("i{}", r / 4 % 6));
            let origin = match r / 24 % 4 {
                0 => Origin::Local,
                n => Origin::Net(IpAddr::from([10, 0, 0, n as u8])),
            };
            if (r / 96).is_multiple_of(3) {
                // Also finishes ids that are unknown or already finished.
                c.finish(&client, &id, CommandResult::ok(&id), !(r / 288).is_multiple_of(4), now);
            } else {
                let _ = c.begin_from(&client, origin, &id, [0; 32], now);
            }
            check(&c);
        }
        // Finish what is still running, then let everything expire.
        let pending: Vec<_> = c.entries.keys().cloned().collect();
        let end = t0 + Duration::from_secs(5000);
        for (client, id) in pending { c.finish(&client, &id, CommandResult::ok(&id), true, end); }
        assert!(matches!(c.begin("last", "1", [0; 32], end + ttl), Begin::Run));
        c.finish("last", "1", CommandResult::ok("1"), false, end + ttl);
        check(&c);
        assert!(c.entries.is_empty() && c.clients.is_empty() && c.origins.is_empty() && c.done.is_empty());
    }
}
