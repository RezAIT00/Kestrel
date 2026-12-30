//! Run with `cargo run -p kestrel-net --example udp_loopback`.

#[cfg(not(target_family = "wasm"))]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    use kestrel_net::{Channel, Peer, UdpTransport};

    let mut client_socket = UdpTransport::bind("127.0.0.1:0")?;
    let mut server_socket = UdpTransport::bind("127.0.0.1:0")?;
    let client_address = client_socket.local_addr()?;
    let server_address = server_socket.local_addr()?;
    let mut client = Peer::new(42);
    let mut server = Peer::new(42);
    println!("UDP loopback {client_address} <-> {server_address}");

    client.send(Channel::ReliableOrdered, b"ready")?;
    let mut joined = false;
    let start = Instant::now();
    loop {
        let now = start.elapsed();
        if now > Duration::from_secs(5) {
            return Err("loopback handshake timed out".into());
        }
        while client.try_transmit(now, |bytes| {
            client_socket.try_send_to(bytes, server_address)
        })? {}
        while let Some((source, bytes)) = server_socket.try_recv_from()? {
            if source == client_address {
                for request in server.receive(bytes)? {
                    if request.payload != b"ready" {
                        return Err("unexpected join request".into());
                    }
                    println!("Server received ready");
                    server.send(Channel::ReliableOrdered, b"joined")?;
                }
            }
        }
        while server.try_transmit(now, |bytes| {
            server_socket.try_send_to(bytes, client_address)
        })? {}
        while let Some((source, bytes)) = client_socket.try_recv_from()? {
            if source == server_address {
                for reply in client.receive(bytes)? {
                    if reply.payload != b"joined" {
                        return Err("unexpected join response".into());
                    }
                    println!("Client received joined");
                    joined = true;
                }
            }
        }
        if joined && client.pending_reliable() == 0 && server.pending_reliable() == 0 {
            println!("Both reliable messages acknowledged");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(target_family = "wasm")]
fn main() {
    eprintln!("The UDP loopback example requires a native target.");
}
