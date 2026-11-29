set shell := ["bash", "-cu"]

bot := "godot --headless --path client --script res://tests/bot.gd --"

# Run the game server (default 0.0.0.0:7777)
server addr="0.0.0.0:7777":
    cargo run --manifest-path server/Cargo.toml -- {{addr}}

# Open a client window that connects straight to a server
client addr="127.0.0.1:7777" name=env_var("USER"):
    godot --path client -- --connect {{addr}} --name {{name}}

# Server unit + integration tests, then Godot bots against a live server
test:
    cargo test --manifest-path server/Cargo.toml
    just e2e

# Godot bots against a throwaway server on port 7799
e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --manifest-path server/Cargo.toml
    server/target/debug/lan-fps-server 127.0.0.1:7799 2>/dev/null &
    server=$!
    trap 'kill $server' EXIT
    sleep 0.3
    {{bot}} --server 127.0.0.1:7799 --name ada
    {{bot}} --server 127.0.0.1:7799 --bad-version
    {{bot}} --server 127.0.0.1:7799 --name one --players 2 --hold 2 &
    first=$!
    sleep 0.3
    {{bot}} --server 127.0.0.1:7799 --name two --players 2
    wait $first
    {{bot}} --server 127.0.0.1:7799 --name target --victim &
    victim=$!
    sleep 1.5
    {{bot}} --server 127.0.0.1:7799 --name shooter --shoot
    wait $victim
