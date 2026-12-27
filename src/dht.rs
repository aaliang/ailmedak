use crate::{
    ALPHA, Contact, K, Lookup, NodeId, RoutingTable, Step,
    krpc::{self, Query, Transaction},
};
use std::{
    collections::{BTreeSet, HashMap},
    io,
    net::{SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::{
    net::UdpSocket,
    time::{Instant, timeout_at},
};

const RPC_TIMEOUT: Duration = Duration::from_secs(2);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_DATAGRAM: usize = 4096;
const MAX_QUERIES: usize = 64;
const MAX_PEERS: usize = 50;

struct Request {
    query: Query,
    addr: SocketAddrV4,
    expected: Option<NodeId>,
    deadline: Instant,
}

type Pending = HashMap<Transaction, Request>;

struct Answer {
    from: Contact,
    nodes: Vec<Contact>,
    peers: Vec<SocketAddrV4>,
}

/// An IPv4-only, read-only Mainline DHT client. Operations on one socket are sequential.
pub struct Dht {
    socket: UdpSocket,
    id: NodeId,
    routing: RoutingTable,
    loopback: bool,
}

impl Dht {
    /// Bind an IPv4 socket. Bind to loopback for a local-only test network.
    pub async fn bind(addr: SocketAddrV4) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr).await?;
        let id = NodeId(rand::random());
        Ok(Self {
            socket,
            id,
            routing: RoutingTable::new(id),
            loopback: addr.ip().is_loopback(),
        })
    }

    /// Ping up to four distinct seed addresses, then perform a lookup for our own node ID.
    pub async fn bootstrap(&mut self, seeds: &[SocketAddrV4]) -> io::Result<()> {
        let deadline = Instant::now() + RPC_TIMEOUT;
        let mut pending = Pending::new();
        let mut seen = BTreeSet::new();
        for addr in seeds
            .iter()
            .copied()
            .filter(|&addr| self.accepts(addr))
            .filter(|addr| seen.insert(*addr))
            .take(ALPHA)
        {
            self.send(
                &mut pending,
                Request {
                    query: Query::Ping,
                    addr,
                    expected: None,
                    deadline,
                },
            )
            .await?;
        }
        if pending.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "no usable IPv4 DHT seeds",
            ));
        }
        let mut responded = false;
        while !pending.is_empty() {
            let Some(answer) = self.receive(&mut pending, deadline).await? else {
                break;
            };
            self.routing.observe(answer.from);
            responded = true;
        }
        if !responded {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no DHT seed responded",
            ));
        }
        self.walk(self.id, Query::FindNode(self.id)).await?;
        Ok(())
    }

    /// Look up peers after bootstrapping. A bounded search may return an empty or partial list.
    pub async fn get_peers(&mut self, info_hash: [u8; 20]) -> io::Result<Vec<SocketAddrV4>> {
        let target = NodeId(info_hash);
        if self.routing.closest(target).is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "bootstrap DHT before looking up peers",
            ));
        }
        self.walk(target, Query::GetPeers(target)).await
    }

    async fn walk(&mut self, target: NodeId, query: Query) -> io::Result<Vec<SocketAddrV4>> {
        let deadline = Instant::now() + LOOKUP_TIMEOUT;
        let mut lookup = Lookup::new(self.id, target, self.routing.closest(target), RPC_TIMEOUT);
        let mut pending = Pending::new();
        let mut sent = 0;
        let mut peers = BTreeSet::new();
        while Instant::now() < deadline && peers.len() < MAX_PEERS {
            let now = Instant::now();
            pending.retain(|_, request| now < request.deadline);
            let wake = if sent < MAX_QUERIES {
                match lookup.poll(now.into_std()) {
                    Step::Query(contact) => {
                        let SocketAddr::V4(addr) = contact.addr else {
                            unreachable!("IPv4 routing table")
                        };
                        self.send(
                            &mut pending,
                            Request {
                                query,
                                addr,
                                expected: Some(contact.id),
                                deadline: (now + RPC_TIMEOUT).min(deadline),
                            },
                        )
                        .await?;
                        sent += 1;
                        continue;
                    }
                    Step::WaitUntil(wake) => Instant::from_std(wake).min(deadline),
                    Step::Finished(_) => break,
                }
            } else if let Some(wake) = pending.values().map(|request| request.deadline).min() {
                wake
            } else {
                break;
            };
            if let Some(answer) = self.receive(&mut pending, wake).await?
                && lookup.reply(Instant::now().into_std(), answer.from, answer.nodes)
            {
                self.routing.observe(answer.from);
                for peer in answer.peers {
                    peers.insert(peer);
                    if peers.len() == MAX_PEERS {
                        break;
                    }
                }
            }
        }
        Ok(peers.into_iter().collect())
    }

    async fn send(&self, pending: &mut Pending, request: Request) -> io::Result<()> {
        let mut transaction = rand::random();
        while pending.contains_key(&transaction) {
            transaction = rand::random();
        }
        let bytes = request.query.encode(self.id, transaction);
        if let Ok(result) =
            timeout_at(request.deadline, self.socket.send_to(&bytes, request.addr)).await
        {
            result?;
            pending.insert(transaction, request);
        }
        Ok(())
    }

    async fn receive(&self, pending: &mut Pending, wake: Instant) -> io::Result<Option<Answer>> {
        let mut bytes = [0; MAX_DATAGRAM + 1];
        while Instant::now() < wake {
            let Ok(result) = timeout_at(wake, self.socket.recv_from(&mut bytes)).await else {
                break;
            };
            let (len, from) = result?;
            if len > MAX_DATAGRAM || Instant::now() >= wake {
                continue;
            }
            let Ok(root) = bencode::decode(&bytes[..len]) else {
                continue;
            };
            let Some(reply) = krpc::decode_reply(&root) else {
                continue;
            };
            let Some(request) = pending.get(&reply.transaction) else {
                continue;
            };
            if from != SocketAddr::V4(request.addr)
                || reply.id == self.id
                || request.expected.is_some_and(|id| id != reply.id)
                || Instant::now() >= request.deadline
                || !reply.answers(request.query)
            {
                continue;
            }
            pending.remove(&reply.transaction);
            let nodes = reply
                .nodes()
                .filter(
                    |contact| matches!(contact.addr, SocketAddr::V4(addr) if self.accepts(addr)),
                )
                .take(2 * K)
                .collect();
            let peers = reply.peers().filter(|&peer| self.accepts(peer)).collect();
            return Ok(Some(Answer {
                from: Contact {
                    id: reply.id,
                    addr: from,
                },
                nodes,
                peers,
            }));
        }
        Ok(None)
    }

    fn accepts(&self, addr: SocketAddrV4) -> bool {
        if addr.port() == 0 {
            return false;
        }
        let ip = addr.ip();
        if self.loopback {
            return ip.is_loopback();
        }
        // Public discovery must not follow referrals into local or special-use networks.
        let [a, b, c, _] = ip.octets();
        !ip.is_private()
            && !ip.is_loopback()
            && !ip.is_link_local()
            && !ip.is_documentation()
            && !matches!(
                (a, b, c),
                (0 | 224..=255, _, _)
                    | (100, 64..=127, _)
                    | (192, 0, 0)
                    | (192, 88, 99)
                    | (198, 18..=19, _)
            )
    }
}
