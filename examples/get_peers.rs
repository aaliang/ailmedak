use ailmedak::Dht;
use std::{
    env,
    error::Error,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    time::Duration,
};
use tokio::{net::lookup_host, time::timeout};

const DEFAULT_SEEDS: &[&str] = &[
    "router.bittorrent.com:6881",
    "router.utorrent.com:6881",
    "dht.transmissionbt.com:6881",
];

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let hash = args
        .next()
        .ok_or("usage: get_peers <40-hex-info-hash> [seed:port ...]")?;
    if hash.len() != 40 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("expected a 40-digit hexadecimal v1 info hash".into());
    }
    let mut info_hash = [0; 20];
    for (i, byte) in info_hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hash[i * 2..i * 2 + 2], 16)?;
    }
    let mut seeds: Vec<_> = args.collect();
    if seeds.is_empty() {
        seeds.extend(DEFAULT_SEEDS.iter().map(ToString::to_string));
    }
    let mut addresses = Vec::new();
    for seed in seeds {
        match timeout(Duration::from_secs(3), lookup_host(&seed)).await {
            Ok(Ok(resolved)) => addresses.extend(resolved.filter_map(|addr| match addr {
                SocketAddr::V4(addr) => Some(addr),
                _ => None,
            })),
            Ok(Err(error)) => eprintln!("could not resolve {seed}: {error}"),
            Err(_) => eprintln!("timed out resolving {seed}"),
        }
    }
    if addresses.is_empty() {
        return Err("no IPv4 DHT seeds resolved".into());
    }
    let ip = if addresses.iter().all(|addr| addr.ip().is_loopback()) {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    let mut dht = Dht::bind(SocketAddrV4::new(ip, 0)).await?;
    dht.bootstrap(&addresses).await?;
    let peers = dht.get_peers(info_hash).await?;
    if peers.is_empty() {
        eprintln!("no peers found");
    }
    for addr in peers {
        println!("{addr}");
    }
    Ok(())
}
