use crate::{ALPHA, Contact, K, NodeId};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Send a request, then poll again to fill remaining parallel slots.
    Query(Contact),
    /// Poll again on a response or at this deadline, whichever comes first.
    WaitUntil(Instant),
    /// Up to K responsive contacts, closest first.
    Finished(Vec<Contact>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Unqueried,
    Pending(Instant),
    Responded,
    Failed,
}

/// One lookup owns its concurrency budget and clock inputs. The transport
/// must match transaction IDs before forwarding replies to this lookup.
pub struct Lookup {
    local: NodeId,
    target: NodeId,
    timeout: Duration,
    candidates: BTreeMap<[u8; 20], (Contact, State)>,
}

impl Lookup {
    pub fn new(
        local: NodeId,
        target: NodeId,
        seeds: impl IntoIterator<Item = Contact>,
        timeout: Duration,
    ) -> Self {
        let mut lookup = Self {
            local,
            target,
            timeout,
            candidates: BTreeMap::new(),
        };
        lookup.add(seeds);
        lookup
    }

    fn add(&mut self, contacts: impl IntoIterator<Item = Contact>) {
        for contact in contacts {
            if contact.id != self.local {
                self.candidates
                    .entry(self.target.distance(contact.id))
                    .or_insert((contact, State::Unqueried));
            }
        }
    }

    /// Returns false for unexpected, late, or duplicate replies.
    pub fn reply(
        &mut self,
        now: Instant,
        from: Contact,
        referrals: impl IntoIterator<Item = Contact>,
    ) -> bool {
        let Some((contact, state)) = self.candidates.get_mut(&self.target.distance(from.id)) else {
            return false;
        };
        if *contact != from || !matches!(*state, State::Pending(deadline) if now < deadline) {
            return false;
        }
        *state = State::Responded;
        self.add(referrals);
        true
    }

    pub fn poll(&mut self, now: Instant) -> Step {
        let mut pending = 0;
        let mut earliest: Option<Instant> = None;
        for (_, state) in self.candidates.values_mut() {
            if let State::Pending(deadline) = *state {
                if deadline <= now {
                    *state = State::Failed;
                } else {
                    pending += 1;
                    earliest = Some(earliest.map_or(deadline, |t| t.min(deadline)));
                }
            }
        }
        if pending < ALPHA {
            let nearest = self
                .candidates
                .values_mut()
                .filter(|(_, s)| *s != State::Failed)
                .take(K);
            for (contact, state) in nearest {
                if *state == State::Unqueried {
                    *state = State::Pending(now + self.timeout);
                    return Step::Query(*contact);
                }
            }
        }
        if let Some(deadline) = earliest {
            return Step::WaitUntil(deadline);
        }
        Step::Finished(
            self.candidates
                .values()
                .filter(|(_, s)| *s == State::Responded)
                .take(K)
                .map(|(c, _)| *c)
                .collect(),
        )
    }
}
