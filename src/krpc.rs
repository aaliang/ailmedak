use crate::{Contact, NodeId};
use bencode::{Bencode, Value};
use std::net::{Ipv4Addr, SocketAddrV4};

pub(crate) type Transaction = [u8; 8];

#[derive(Clone, Copy)]
pub(crate) enum Query {
    Ping,
    FindNode(NodeId),
    GetPeers(NodeId),
}

impl Query {
    pub(crate) fn encode(self, id: NodeId, transaction: Transaction) -> Vec<u8> {
        let mut out = b"d1:ad2:id".to_vec();
        Bencode::ByteString(&id.0).encode(&mut out);
        let name = match self {
            Self::Ping => b"ping".as_slice(),
            Self::FindNode(target) => {
                out.extend_from_slice(b"6:target");
                Bencode::ByteString(&target.0).encode(&mut out);
                b"find_node"
            }
            Self::GetPeers(hash) => {
                out.extend_from_slice(b"9:info_hash");
                Bencode::ByteString(&hash.0).encode(&mut out);
                b"get_peers"
            }
        };
        out.extend_from_slice(b"e1:q");
        Bencode::ByteString(name).encode(&mut out);
        out.extend_from_slice(b"2:roi1e1:t");
        Bencode::ByteString(&transaction).encode(&mut out);
        out.extend_from_slice(b"1:y1:qe");
        out
    }
}

pub(crate) struct Reply<'a> {
    pub transaction: Transaction,
    pub id: NodeId,
    nodes: Option<&'a [u8]>,
    values: Option<&'a [Value<'a>]>,
}

pub(crate) fn decode_reply<'a>(root: &'a Value<'a>) -> Option<Reply<'a>> {
    if root.get("y")?.bytes().ok()? != b"r" {
        return None;
    }
    let transaction = root.get("t")?.bytes().ok()?.try_into().ok()?;
    let body = root.get("r")?;
    let id = NodeId(body.get("id")?.bytes().ok()?.try_into().ok()?);
    let nodes = match body.get("nodes") {
        Some(nodes) => {
            let bytes = nodes.bytes().ok()?;
            if !bytes.as_chunks::<26>().1.is_empty() {
                return None;
            }
            Some(bytes)
        }
        None => None,
    };
    let values = match body.get("values").map(|v| &v.kind) {
        Some(Bencode::List(values)) => Some(values.as_slice()),
        Some(_) => return None,
        None => None,
    };
    Some(Reply {
        transaction,
        id,
        nodes,
        values,
    })
}

impl Reply<'_> {
    pub(crate) fn answers(&self, query: Query) -> bool {
        match query {
            Query::Ping => true,
            Query::FindNode(_) => self.nodes.is_some(),
            Query::GetPeers(_) => self.nodes.is_some() || self.values.is_some(),
        }
    }

    pub(crate) fn nodes(&self) -> impl Iterator<Item = Contact> {
        self.nodes
            .unwrap_or_default()
            .as_chunks::<26>()
            .0
            .iter()
            .map(|data| Contact {
                id: NodeId(*data.first_chunk::<20>().expect("26-byte node record")),
                addr: endpoint(data.last_chunk::<6>().expect("26-byte node record")).into(),
            })
    }

    pub(crate) fn peers(&self) -> impl Iterator<Item = SocketAddrV4> {
        self.values.unwrap_or_default().iter().filter_map(|value| {
            let bytes = value.bytes().ok()?.try_into().ok()?;
            Some(endpoint(bytes))
        })
    }
}

fn endpoint(&[a, b, c, d, hi, lo]: &[u8; 6]) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::new(a, b, c, d), u16::from_be_bytes([hi, lo]))
}
