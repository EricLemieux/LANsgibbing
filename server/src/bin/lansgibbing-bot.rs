use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::process::exit;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use lansgibbing_server::bot::{self, NavCache};

const USAGE: &str = "\
usage: lansgibbing-bot [options] [ADDR]
  ADDR           server to join (default 127.0.0.1:7777)
  --count N      how many bots to run (default 1)
  -V, --version  print the version

Each bot picks a name ending in (bot) and a colour, joins, and plays at the
skill the server gives it (its --bot-skill) until the server drops it or
you stop them all with Ctrl-C.";

fn main() {
    let mut addr = "127.0.0.1:7777".to_string();
    let mut count = 1;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--count" => {
                let value = args.next().unwrap_or_else(|| fail("--count needs a value"));
                count = value.parse().ok().filter(|&n| n > 0).unwrap_or_else(|| fail(&format!("bad count {value}")));
            }
            "-V" | "--version" => {
                println!("lansgibbing-bot {}", lansgibbing_server::VERSION);
                return;
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            flag if flag.starts_with('-') => fail(&format!("unknown option {flag}")),
            _ => addr = arg,
        }
    }
    let server: SocketAddr = addr
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .unwrap_or_else(|| fail(&format!("can't find {addr}")));

    let navs = Arc::new(NavCache::default());
    let threads: Vec<_> = (0..count)
        .map(|_| {
            let navs = navs.clone();
            let any = if server.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
            let socket = UdpSocket::bind(any).unwrap_or_else(|e| fail(&format!("can't open a socket: {e}")));
            std::thread::spawn(move || bot::run(socket, server, &AtomicBool::new(false), &navs))
        })
        .collect();
    let mut failed = false;
    for thread in threads {
        if let Err(e) = thread.join().unwrap_or_else(|_| Err("crashed".into())) {
            eprintln!("bot: {e}");
            failed = true;
        }
    }
    exit(failed as i32);
}

fn fail(message: &str) -> ! {
    eprintln!("{message}\n{USAGE}");
    exit(2);
}
