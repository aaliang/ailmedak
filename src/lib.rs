#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod dht;
mod krpc;
mod lookup;
mod routing;

pub use dht::Dht;
pub use lookup::{Lookup, Step};
pub use routing::{Observation, RoutingTable};

use std::net::SocketAddr;

pub const K: usize = 8;
pub const ALPHA: usize = 4;

/// Most significant byte first, so array ordering also orders XOR distances.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(pub [u8; 20]);

impl NodeId {
    pub fn distance(self, other: Self) -> [u8; 20] {
        std::array::from_fn(|i| self.0[i] ^ other.0[i])
    }

    /// The least significant bit is bucket 0. Self has no bucket.
    pub fn bucket_index(self, other: Self) -> Option<usize> {
        self.distance(other)
            .into_iter()
            .rev()
            .enumerate()
            .rfind(|&(_, byte)| byte != 0)
            .map(|(i, byte)| i * 8 + byte.ilog2() as usize)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Contact {
    pub id: NodeId,
    pub addr: SocketAddr,
}
