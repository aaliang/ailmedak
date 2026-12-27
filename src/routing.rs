use crate::{Contact, K, NodeId};

#[derive(Debug, PartialEq, Eq)]
pub enum Observation {
    IgnoredSelf,
    Recorded,
    /// Bucket full. Probe this incumbent before considering replacement.
    Probe(Contact),
}

pub struct RoutingTable {
    local: NodeId,
    buckets: [Vec<Contact>; 160],
}

impl RoutingTable {
    pub fn new(local: NodeId) -> Self {
        Self {
            local,
            buckets: std::array::from_fn(|_| Vec::new()),
        }
    }

    /// Record a directly observed node, not an unverified referral.
    pub fn observe(&mut self, contact: Contact) -> Observation {
        let Some(i) = self.local.bucket_index(contact.id) else {
            return Observation::IgnoredSelf;
        };
        let bucket = &mut self.buckets[i];
        bucket.retain(|c| c.id != contact.id);
        if bucket.len() == K {
            return Observation::Probe(bucket[0]);
        }
        bucket.push(contact);
        Observation::Recorded
    }

    /// Apply a failed probe only if its subject is still the oldest contact.
    pub fn replace_unresponsive(&mut self, old: Contact, new: Contact) -> bool {
        let Some(i) = self.local.bucket_index(old.id) else {
            return false;
        };
        let bucket = &mut self.buckets[i];
        if self.local.bucket_index(new.id) != Some(i)
            || bucket.len() != K
            || bucket[0] != old
            || bucket.iter().any(|c| c.id == new.id)
        {
            return false;
        }
        bucket.remove(0);
        bucket.push(new);
        true
    }

    pub fn closest(&self, target: NodeId) -> Vec<Contact> {
        let mut contacts: Vec<_> = self.buckets.iter().flatten().copied().collect();
        contacts.sort_unstable_by_key(|c| target.distance(c.id));
        contacts.truncate(K);
        contacts
    }
}
