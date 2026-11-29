//! Wire-compatibility spike: a rusty_enet host that echoes every packet back
//! to its sender on the same channel: unreliable on channel 0, reliable on 1.

use std::net::UdpSocket;
use std::time::Duration;

use rusty_enet::{Event, Host, HostSettings, Packet};

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:7777".into());
    let socket = UdpSocket::bind(&addr).expect("bind");
    let mut host = Host::new(
        socket,
        HostSettings {
            peer_limit: 32,
            channel_limit: 2,
            ..Default::default()
        },
    )
    .expect("host");
    println!("listening on {addr}");

    loop {
        while let Some(event) = host.service().expect("service") {
            match event {
                Event::Connect { peer, data } => {
                    println!("connect peer={:?} data={data} channels={}", peer.id(), peer.channel_count());
                }
                Event::Disconnect { peer, data } => {
                    println!("disconnect peer={:?} data={data}", peer.id());
                }
                Event::Receive { peer, channel_id, packet } => {
                    let kind = packet.kind();
                    println!(
                        "recv peer={:?} ch={channel_id} kind={kind:?} len={} {:?}",
                        peer.id(),
                        packet.data().len(),
                        String::from_utf8_lossy(packet.data())
                    );
                    // Choose reliability by channel. rusty_enet 0.4.1's
                    // Packet::kind() ORs in !FLAG_SENT, so it reports every
                    // received packet as Reliable.
                    let reply = match channel_id {
                        0 => Packet::unreliable(packet.data()),
                        _ => Packet::reliable(packet.data()),
                    };
                    peer.send(channel_id, &reply).expect("send");
                }
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}
