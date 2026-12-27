# ailmedak

Kademlia spelled backwards. A Rust 2024 library for routing, iterative node lookup, and **read-only BitTorrent v1 peer discovery**. The active crate forbids unsafe code.

The 2016 Rust 1.5 prototype (custom UDP protocol, client, cluster scripts and original tests) is archived in `legacy/`, outside the active build. It contains unsafe uninitialized memory and is for historical reference only. This is a new API, not a drop-in replacement for those binaries.

## Using the core

`NodeId` is 20 bytes, most significant byte first. `RoutingTable` uses 160 fixed XOR-distance buckets of eight contacts. Call `observe` for direct observations only. If it returns `Observation::Probe`, ping the incumbent; on success observe it again, or on timeout call `replace_unresponsive` with the incumbent and replacement.

```rust
use ailmedak::{Contact, Lookup, NodeId, RoutingTable, Step};
use std::time::{Duration, Instant};

let local = NodeId([0; 20]);
let target = NodeId([1; 20]);
let seed = Contact { id: NodeId([2; 20]), addr: ([127, 0, 0, 1], 3000).into() };
let mut table = RoutingTable::new(local);
table.observe(seed);
let mut lookup = Lookup::new(local, target, table.closest(target), Duration::from_secs(2));
let now = Instant::now();
assert_eq!(lookup.poll(now), Step::Query(seed));
assert!(lookup.reply(now, seed, []));
assert_eq!(lookup.poll(now), Step::Finished(vec![seed]));
```

Poll repeatedly on `Query` to fill up to four slots per lookup. On `WaitUntil`, wait for a reply or the deadline, then poll again. Supply monotonic times. `Finished` returns up to eight responsive nodes in XOR-distance order, not torrent peers.

The core has no network I/O. The caller owns sockets, transaction matching, and overall time and referral limits. The included `Dht` client handles these for BitTorrent.

## BitTorrent peer discovery

```sh
cargo run --locked --example get_peers -- <40-hex-v1-info-hash> [seed:port ...]
```

This contacts public bootstrap routers unless you supply seed addresses. It prints one IPv4 peer address per line. For a local network fixture, pass loopback seeds only; public mode ignores referrals and peers at local or special-use addresses.

In a Tokio application, use `Dht::bind`, `bootstrap`, then `get_peers(info_hash)`. Bootstrap pings up to four distinct IPv4 seeds and searches for the local node ID. Peer discovery searches for the torrent info hash and returns up to 50 unique endpoints. The lookup can return partial or empty results when peers aren't found within its time or query budget. Reuse the client across sequential lookups to keep the in-memory routing table.

The client speaks [BEP 5](https://www.bittorrent.org/beps/bep_0005.html) KRPC with the [BEP 43](https://www.bittorrent.org/beps/bep_0043.html) read-only flag. It reuses the standalone bencode crate pinned to a revision of `aaliang/bittorrent`; it does not depend on the downloader. No serving, announcements, background routing maintenance, persistence, IPv6, or downloader integration. A torrent client must not use DHT for [private torrents](https://www.bittorrent.org/beps/bep_0027.html).

## Check

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

Core tests advance a simulated clock without sleeping. DHT tests use loopback UDP; no public DHT nodes are required.
