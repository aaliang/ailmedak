use ailmedak::Dht;
use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::{net::UdpSocket, time::timeout};

const HASH: [u8; 20] = [0xab; 20];
const LOCAL: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);

async fn request(socket: &UdpSocket, query: &[u8]) -> (SocketAddr, [u8; 8], [u8; 20]) {
    let mut packet = [0; 512];
    let (len, from) = socket.recv_from(&mut packet).await.unwrap();
    let root = bencode::decode(&packet[..len]).unwrap();
    assert_eq!(root.field("y").unwrap().bytes().unwrap(), b"q");
    assert_eq!(root.field("q").unwrap().bytes().unwrap(), query);
    assert_eq!(root.field("ro").unwrap().unsigned().unwrap(), 1);
    let args = root.field("a").unwrap();
    let id = args
        .field("id")
        .unwrap()
        .bytes()
        .unwrap()
        .try_into()
        .unwrap();
    if query == b"get_peers" {
        assert_eq!(args.field("info_hash").unwrap().bytes().unwrap(), HASH);
    } else if query == b"find_node" {
        assert_eq!(args.field("target").unwrap().bytes().unwrap(), id);
    }
    (
        from,
        root.field("t")
            .unwrap()
            .bytes()
            .unwrap()
            .try_into()
            .unwrap(),
        id,
    )
}

fn response(id: u8, transaction: [u8; 8], fields: &[u8]) -> Vec<u8> {
    let mut out = b"d1:rd2:id20:".to_vec();
    out.extend_from_slice(&[id; 20]);
    out.extend_from_slice(fields);
    out.extend_from_slice(b"e1:t8:");
    out.extend_from_slice(&transaction);
    out.extend_from_slice(b"1:y1:re");
    out
}

fn referral(id: u8, addr: SocketAddrV4) -> Vec<u8> {
    let mut fields = b"5:nodes26:".to_vec();
    fields.extend_from_slice(&[id; 20]);
    fields.extend_from_slice(&addr.ip().octets());
    fields.extend_from_slice(&addr.port().to_be_bytes());
    fields
}

#[tokio::test]
async fn bootstraps_and_discovers_peers_over_multiple_udp_hops() {
    let seed = UdpSocket::bind(LOCAL).await.unwrap();
    let relay = UdpSocket::bind(LOCAL).await.unwrap();
    let leaf = UdpSocket::bind(LOCAL).await.unwrap();
    let [seed_addr, relay_addr, leaf_addr] = [&seed, &relay, &leaf].map(|socket| {
        let SocketAddr::V4(addr) = socket.local_addr().unwrap() else {
            unreachable!()
        };
        addr
    });

    let seed_task = async {
        let (from, tx, id) = request(&seed, b"ping").await;
        seed.send_to(&response(1, tx, b""), from).await.unwrap();
        let (from, tx, find_id) = request(&seed, b"find_node").await;
        assert_eq!(id, find_id);
        seed.send_to(&response(1, tx, b"5:nodes0:"), from)
            .await
            .unwrap();
        let (from, tx, get_id) = request(&seed, b"get_peers").await;
        assert_eq!(id, get_id);
        seed.send_to(&response(1, tx, &referral(2, relay_addr)), from)
            .await
            .unwrap();
    };
    let referral_task = async {
        let (from, tx, _) = request(&relay, b"get_peers").await;
        let mut other_tx = tx;
        other_tx[0] ^= 1;
        let unexpected = b"6:valuesl6:\x7f\x00\x00\x01\x00\x01e";
        leaf.send_to(&response(2, tx, unexpected), from)
            .await
            .unwrap();
        for packet in [
            response(2, other_tx, unexpected),
            response(9, tx, unexpected),
            response(2, tx, b"5:nodes1:x"),
        ] {
            relay.send_to(&packet, from).await.unwrap();
        }
        let fields = [
            referral(3, leaf_addr).as_slice(),
            b"6:valuesl6:\x7f\x00\x00\x01\x1a\xe1e",
        ]
        .concat();
        relay
            .send_to(&response(2, tx, &fields), from)
            .await
            .unwrap();
        let (from, tx, _) = request(&leaf, b"get_peers").await;
        leaf.send_to(&response(3, tx,
            b"6:valuesl6:\x7f\x00\x00\x01\x1a\xe16:\x7f\x00\x00\x01\x1a\xe26:\x7f\x00\x00\x01\x00\x006:\x0a\x00\x00\x01\x1a\xe23:bade"), from).await.unwrap();
    };
    let client = async {
        let mut dht = Dht::bind(LOCAL).await.unwrap();
        dht.bootstrap(&[seed_addr, seed_addr]).await.unwrap();
        assert_eq!(
            dht.get_peers(HASH).await.unwrap(),
            [
                SocketAddrV4::new(Ipv4Addr::LOCALHOST, 6881),
                SocketAddrV4::new(Ipv4Addr::LOCALHOST, 6882),
            ]
        );
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(seed_task, referral_task, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_unresponsive_seed_does_not_bootstrap_the_client() {
    let silent = UdpSocket::bind(LOCAL).await.unwrap();
    let SocketAddr::V4(seed) = silent.local_addr().unwrap() else {
        unreachable!()
    };
    let mut dht = Dht::bind(LOCAL).await.unwrap();
    assert_eq!(
        dht.bootstrap(&[seed]).await.unwrap_err().kind(),
        std::io::ErrorKind::TimedOut
    );
    assert_eq!(
        dht.get_peers(HASH).await.unwrap_err().kind(),
        std::io::ErrorKind::NotConnected
    );
}
