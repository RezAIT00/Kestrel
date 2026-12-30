use super::*;
use kestrel_arena::host::Host;
use std::{
    io::{self, Write},
    thread,
    time::{Duration, Instant},
};

const USAGE: &str = "Arc Rally | Kestrel
  kestrel-arena                            Play against a bot or a friend
  kestrel-arena --serve [IP:PORT]          Host a two-player room
  kestrel-arena --connect ws://IP:PORT     Join a room with graphics
  kestrel-arena --probe ws://IP:PORT       Join as a headless bot for 300 ticks
Options
  --ticks N      Stop a host or probe after N ticks
  --frames N     Stop a graphical session after N frames
  --local        Start two-player keyboard mode
  --practice     Start solo practice
The default host address is 127.0.0.1:3791. Use only a trusted network.";
fn pace(start: Instant, tick: u64) {
    let target = Duration::from_secs_f64(tick as f64 / 60.);
    if let Some(remaining) = target.checked_sub(start.elapsed()) {
        thread::sleep(remaining);
    }
}

fn serve(addr: &str, limit: u64) -> Result<(), String> {
    let mut h = Host::bind(addr.parse().map_err(|_| "Use an IP address and port")?)
        .map_err(|e| e.to_string())?;
    let here = h.local_addr().map_err(|e| e.to_string())?;
    println!("Listening on ws://{here}");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut last = 0;
    for tick in 1..=limit {
        h.step().map_err(|e| e.to_string())?;
        if h.humans() != last {
            last = h.humans();
            println!("Room occupancy {}/2 at host tick {tick}", last.count_ones());
        }
        pace(start, tick);
    }
    println!(
        "{}",
        json!({"kind":"host","peers":h.joins,"peak":h.peak_players,"controls":h.commands,"ticks":limit})
    );
    Ok(())
}
fn probe(endpoint: &str, limit: u64) -> Result<(), String> {
    let mut client = Client::connect(endpoint).map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut peak = 0;
    for tick in 1..=limit {
        let drive = client
            .authority()
            .zip(client.seat())
            .map_or(Drive::default(), |(a, i)| a.bot(i));
        client.step(drive)?;
        peak = peak.max(client.humans().count_ones());
        pace(start, tick);
    }
    let auth = client.authority().ok_or("No server snapshot received")?;
    println!(
        "{}",
        json!({"kind":"probe","seat":client.seat(),"ack":client.ack(),"snapshots":client.snapshots(),
        "tick":auth.tick,"peak":peak,"score":auth.score,"touches":auth.touches})
    );
    Ok(())
}

pub fn launch() -> Result<(), String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut mode = None;
    let mut endpoint = None;
    let mut ticks = None;
    let mut frames = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            "--ticks" | "--frames" => {
                let n = args
                    .next()
                    .and_then(|n| n.parse::<u64>().ok())
                    .filter(|n| *n > 0)
                    .ok_or("Expected a positive number")?;
                if arg == "--ticks" {
                    ticks = Some(n);
                } else {
                    frames = Some(n);
                }
            }
            "--practice" | "--local" | "--serve" | "--probe" | "--connect" if mode.is_none() => {
                if matches!(arg.as_str(), "--probe" | "--connect") {
                    endpoint = Some(args.next().ok_or("Missing WebSocket endpoint")?);
                }
                if arg == "--serve" && args.peek().is_some_and(|a| !a.starts_with("--")) {
                    endpoint = args.next();
                }
                mode = Some(arg);
            }
            _ => return Err(USAGE.to_owned()),
        }
    }
    if matches!(mode.as_deref(), Some("--serve" | "--probe")) && frames.is_some() {
        return Err("Use --ticks for a host or probe".to_owned());
    }
    match mode.as_deref() {
        Some("--serve") => {
            return serve(
                endpoint.as_deref().unwrap_or("127.0.0.1:3791"),
                ticks.unwrap_or(u64::MAX),
            );
        }
        Some("--probe") => return probe(endpoint.as_deref().unwrap(), ticks.unwrap_or(300)),
        _ if ticks.is_some() => return Err("Use --frames for a graphical session".into()),
        _ => {}
    }
    let mut game = GameView {
        limit: frames,
        ..Default::default()
    };
    match mode.as_deref() {
        Some("--connect") => game.join(endpoint.unwrap())?,
        Some("--local") => game.start(Mode::Local),
        Some("--practice") => game.start(Mode::Solo),
        _ => {}
    }
    super::launch(game);
    Ok(())
}
