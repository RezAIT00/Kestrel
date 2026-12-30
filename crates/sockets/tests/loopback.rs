#![cfg(not(target_arch = "wasm32"))]
use kestrel_sockets::{Error, Listener, MAX_MESSAGE, QUEUE_CAPACITY, Socket, State};
use std::{
    net::TcpStream,
    thread,
    time::{Duration, Instant},
};
use tungstenite::client::IntoClientRequest;

fn host(limit: usize) -> (Listener, String) {
    let host = Listener::bind("127.0.0.1:0".parse().unwrap(), limit).unwrap();
    let endpoint = format!("ws://{}/play", host.local_addr().unwrap());
    (host, endpoint)
}
fn until<T>(mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(result) = check() {
            return result;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "network test timed out"
        );
        thread::yield_now();
        thread::sleep(Duration::from_millis(1));
    }
}
fn accept(host: &Listener) -> Socket {
    until(|| host.try_accept().unwrap()).0
}
fn pair() -> (Socket, Socket) {
    let (host, endpoint) = host(2);
    let a = Socket::connect(&endpoint).unwrap();
    let b = accept(&host);
    until(|| (a.state() == State::Open && b.state() == State::Open).then_some(()));
    (a, b)
}

#[test]
fn invalid_endpoints_do_not_create_workers() {
    for entry in [
        "",
        "https://127.0.0.1",
        "ws://user@host",
        "ws://",
        "ws://example.com/#here",
        "ws://invalid addr",
        "ws://example.com\\",
        "wss://127.0.0.1",
    ] {
        assert_eq!(Socket::connect(entry).unwrap_err(), Error::InvalidEndpoint);
    }
    assert!(Listener::bind("127.0.0.1:0".parse().unwrap(), 0).is_err());
}

#[test]
fn both_directions_maximum_and_empty_messages_and_clean_close() {
    let (mut a, mut b) = pair();
    assert!(a.try_recv().is_none());
    assert_eq!(a.try_send(&vec![0; MAX_MESSAGE + 1]), Err(Error::TooLarge));
    for payload in [vec![], vec![0, 9, 1, 0], vec![125; MAX_MESSAGE]] {
        a.try_send(&payload).unwrap();
        b.try_send(&payload).unwrap();
        assert_eq!(until(|| b.try_recv()), payload);
        assert_eq!(until(|| a.try_recv()), payload);
    }
    b.close();
    assert_eq!(b.try_send(&[]), Err(Error::NotOpen));
    until(|| (a.state() == State::Closed).then_some(()));
}

#[test]
fn stalled_reader_fails_at_bounded_queue_without_growing_forever() {
    let (a, mut b) = pair();
    for i in 0..=QUEUE_CAPACITY {
        until(|| match a.try_send(&[i as u8]) {
            Ok(()) => Some(()),
            Err(Error::Busy) => None,
            Err(e) => panic!("unexpected error {e}"),
        });
    }
    until(|| (b.state() == State::Failed).then_some(()));
    for i in 0..QUEUE_CAPACITY {
        assert_eq!(b.try_recv(), Some(vec![i as u8]));
    }
    assert!(b.try_recv().is_none());
}

#[test]
fn full_listener_refuses_second_connection_then_recovers() {
    let (host, endpoint) = host(1);
    let a = Socket::connect(&endpoint).unwrap();
    let mut b = accept(&host);
    until(|| (a.state() == State::Open).then_some(()));
    let extra = Socket::connect(&endpoint).unwrap();
    until(|| {
        assert!(host.try_accept().unwrap().is_none());
        (extra.state() == State::Failed).then_some(())
    });
    b.close();
    until(|| (a.state() == State::Closed).then_some(()));
    let c = Socket::connect(&endpoint).unwrap();
    let d = accept(&host);
    until(|| (c.state() == State::Open && d.state() == State::Open).then_some(()));
}

#[test]
fn browser_origin_is_checked_and_text_is_rejected() {
    for (origin, allowed) in [
        ("https://untrusted.invalid", false),
        ("null", true),
        ("http://localhost:7890", true),
    ] {
        let (mut host, endpoint) = host(1);
        host.set_web_origin(Some("http://localhost:7890".into()));
        let tcp = TcpStream::connect(host.local_addr().unwrap()).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let b = accept(&host);
        let mut request = endpoint.into_client_request().unwrap();
        request
            .headers_mut()
            .insert("origin", origin.parse().unwrap());
        let stream = tungstenite::client(request, tcp);
        assert_eq!(stream.is_ok(), allowed);
        if let Ok((mut ws, _)) = stream {
            ws.send(tungstenite::Message::text("text is not supported"))
                .unwrap();
        }
        until(|| (b.state() == State::Failed).then_some(()));
    }
}
