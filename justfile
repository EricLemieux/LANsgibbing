set shell := ["bash", "-cu"]

bot := "godot --headless --path client --script res://tests/bot.gd --"

# Run the game server; pass options through, e.g. `just server --map maps/duel.map`
server *args:
    cargo run --manifest-path server/Cargo.toml -- {{args}}

# Open a client window that connects straight to a server
client addr="127.0.0.1:7777" name=env_var("USER"):
    godot --path client -- --connect {{addr}} --name {{name}}

# Server unit + integration tests, then Godot bots against a live server
test:
    cargo test --manifest-path server/Cargo.toml
    just e2e

# Godot bots against throwaway servers on ports 7795-7799
e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    srv=server/target/debug/lan-fps-server
    cargo build -q --manifest-path server/Cargo.toml
    pids=()
    trap 'kill "${pids[@]}" 2>/dev/null; rm -f "$big" "$db" "$db-wal" "$db-shm" "$kicklog"' EXIT
    # A ~50 KB map, so MapData reaches Godot in several ENet fragments.
    big=$(mktemp --suffix .map)
    db=$(mktemp -u --suffix .db)
    kicklog=$(mktemp)
    {
        printf 'lan-fps-map 1\nname big\nbounds -100 -100 100 100\nspawn 0 0 0 0\n'
        for i in $(seq 0 1999); do
            x=$((2 + i % 40 * 2)); z=$((2 + i / 40 * 2))
            echo "box $x 0 $z $x.5 1.25 $z.5"
        done
    } > "$big"
    $srv --bind 127.0.0.1:7799 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7798 --map maps/duel.map --score-limit 1 --intermission 2 --db "$db" --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7797 --map "$big" --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7796 --no-db --admin 127.0.0.1:8796 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7795 --map maps/duel.map --no-db --no-admin 2>/dev/null & pids+=($!)
    sleep 0.3

    {{bot}} --server 127.0.0.1:7799 --name ada
    {{bot}} --server 127.0.0.1:7799 --bad-version
    {{bot}} --server 127.0.0.1:7799 --name one --players 2 --hold 2 &
    first=$!
    sleep 0.3
    {{bot}} --server 127.0.0.1:7799 --name two --players 2
    wait $first

    {{bot}} --server 127.0.0.1:7798 --name target --victim &
    victim=$!
    sleep 1.5
    {{bot}} --server 127.0.0.1:7798 --name shooter --shoot --round-end
    wait $victim

    {{bot}} --server 127.0.0.1:7797 --name big

    # Lag compensation: shots aimed 0.3 m behind a strafing target's centre,
    # as the shooter sees it, all hit. Without rewinding, most miss.
    {{bot}} --server 127.0.0.1:7795 --name strafer --victim --strafe &
    victim=$!
    sleep 1.5
    {{bot}} --server 127.0.0.1:7795 --name sniper --shoot --trail 0.3 --accuracy 100
    wait $victim

    # Kick a Godot client from the web admin. It's the only player, so ID 0.
    {{bot}} --server 127.0.0.1:7796 --name kickme --expect-kick > "$kicklog" &
    kicked=$!
    for _ in $(seq 100); do grep -q 'waiting to be kicked' "$kicklog" && break; sleep 0.1; done
    curl -sf -X POST -H 'HX-Request: true' http://127.0.0.1:8796/kick/0
    echo
    wait $kicked && cat "$kicklog" || { cat "$kicklog"; exit 1; }

# Re-export a map scene from client/maps_src to maps/
export-map name="arena":
    godot --headless --path client --script res://tools/export_map.gd -- res://maps_src/{{name}}.tscn {{justfile_directory()}}/maps/{{name}}.map
