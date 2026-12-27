# ailmedak

Kademlia spelled backwards. A Rust 2024 library for routing and iterative node lookup, with no dependencies or unsafe code in the active crate.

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

The caller owns sockets, transaction matching, and overall time and referral limits. No wire protocol, persistent storage, or BitTorrent integration yet. The next milestone is read-only BEP 5 peer discovery.

## Check

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

The tests run offline and advance a simulated clock without sleeping.
