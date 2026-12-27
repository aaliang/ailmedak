use ailmedak::{ALPHA, Contact, K, Lookup, NodeId, Observation, RoutingTable, Step};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(1);

fn node(n: u8) -> Contact {
    let mut bytes = [0; 20];
    bytes[19] = n;
    Contact {
        id: NodeId(bytes),
        addr: ([127, 0, 0, 1], 3000 + u16::from(n)).into(),
    }
}

#[test]
fn bucket_boundaries_and_self() {
    let local = NodeId([0; 20]);
    assert_eq!(local.bucket_index(local), None);
    assert_eq!(local.bucket_index(NodeId([1; 20])), Some(152));
    for i in 0..160 {
        let mut other = local;
        other.0[19 - i / 8] = 1 << (i % 8);
        assert_eq!(local.bucket_index(other), Some(i));
        assert_eq!(other.bucket_index(local), Some(i));
    }
}

#[test]
fn refresh_and_probe_oldest_before_replacing() {
    let mut table = RoutingTable::new(node(0).id);
    assert_eq!(table.observe(node(0)), Observation::IgnoredSelf);
    for n in 16..24 {
        assert_eq!(table.observe(node(n)), Observation::Recorded);
    }
    assert_eq!(table.observe(node(24)), Observation::Probe(node(16)));
    let mut moved = node(16);
    moved.addr.set_port(5000);
    table.observe(moved);
    assert!(!table.replace_unresponsive(node(16), node(24)));
    assert_eq!(table.observe(node(24)), Observation::Probe(node(17)));
    assert!(table.replace_unresponsive(node(17), node(24)));
    let closest = table.closest(node(16).id);
    assert_eq!(closest.len(), K);
    assert_eq!(closest[0], moved);
    assert!(closest.contains(&node(24)));
    assert!(!closest.contains(&node(17)));
}

#[test]
fn nearest_is_by_xor_across_buckets() {
    let mut table = RoutingTable::new(node(0).id);
    for n in 1..16 {
        table.observe(node(n));
    }
    assert_eq!(
        table.closest(node(15).id),
        (8..16).rev().map(node).collect::<Vec<_>>()
    );
}

#[test]
fn independent_lookups_expire_and_ignore_late_responses() {
    let now = Instant::now();
    let mut a = Lookup::new(node(99).id, node(0).id, (1..=5).map(node), TIMEOUT);
    let mut b = Lookup::new(node(99).id, node(0).id, [node(1)], TIMEOUT);
    for n in 1..=ALPHA {
        assert_eq!(a.poll(now), Step::Query(node(n as u8)));
    }
    assert_eq!(a.poll(now), Step::WaitUntil(now + TIMEOUT));
    assert_eq!(b.poll(now), Step::Query(node(1)));
    assert!(b.reply(now, node(1), []));
    assert_eq!(b.poll(now), Step::Finished(vec![node(1)]));
    assert!(!a.reply(now + TIMEOUT, node(1), [node(0)]));
    assert_eq!(a.poll(now + TIMEOUT), Step::Query(node(5)));
    assert_eq!(a.poll(now + TIMEOUT * 2), Step::Finished(vec![]));
}

#[test]
fn referrals_require_a_matching_pending_contact() {
    let now = Instant::now();
    let mut lookup = Lookup::new(node(0).id, node(2).id, [node(1)], TIMEOUT);
    assert!(!lookup.reply(now, node(1), []));
    assert_eq!(lookup.poll(now), Step::Query(node(1)));
    let mut wrong = node(1);
    wrong.addr.set_port(8000);
    assert!(!lookup.reply(now, wrong, [node(2)]));
    assert!(lookup.reply(now, node(1), [node(0), node(1)]));
    assert!(!lookup.reply(now, node(1), [node(2)]));
    assert_eq!(lookup.poll(now), Step::Finished(vec![node(1)]));
}

#[test]
fn multi_hop_lookup_converges_despite_loss_and_cycles() {
    let mut now = Instant::now();
    let mut lookup = Lookup::new(node(0).id, node(31).id, [node(1)], TIMEOUT);
    let mut queried = std::collections::HashSet::new();
    let mut replies = Vec::new();
    loop {
        match lookup.poll(now) {
            Step::Query(c) => {
                assert!(queried.insert(c.id));
                let n = c.id.0[19];
                if n != 30 {
                    replies.push(c);
                }
            }
            Step::WaitUntil(deadline) => {
                if let Some(c) = replies.pop() {
                    let n = c.id.0[19];
                    let referrals = (n - 1..=(n + 6).min(31)).map(node);
                    assert!(lookup.reply(now, c, referrals));
                } else {
                    now = deadline;
                }
            }
            Step::Finished(found) => {
                assert!(queried.contains(&node(30).id));
                assert_eq!(found, [31, 29, 28, 27, 26, 25, 24, 23].map(node));
                break;
            }
        }
    }
}
