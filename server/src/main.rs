use lan_fps_server::server::Server;

fn main() {
    let addr = std::env::args().nth(1).unwrap_or_else(|| "0.0.0.0:7777".into());
    let server = match Server::bind(&addr) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("failed to bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!("lan-fps server listening on {}", server.local_addr().map_or(addr, |a| a.to_string()));
    server.run();
}
