set shell := ["bash", "-cu"]

bot := "godot --headless --path client --script res://tests/bot.gd --"

# Run the game server; pass options through, e.g. `just server --map maps/duel.map`
server *args:
    cargo run --manifest-path server/Cargo.toml -- {{args}}

# Run bots on their own against a server, e.g. `just bots --count 3 192.168.1.20:7777`
bots *args:
    cargo run -q --manifest-path server/Cargo.toml --bin lansgibbing-bot -- {{args}}

# Rounds run in memory, many at once and much faster than real time; 1000
# take under a minute on 8 cores. Ratings carry on between runs (`--fresh`
# starts over). Extra args go to lansgibbing-ladder, e.g.
# `just bot-ladder 500 --players 6 --maps vale`; `just bot-ladder 0 --help`.
# Rate each bot skill by Elo over ROUNDS bot-only rounds: data/bot-ladder.db, CSVs in dist/bot-ladder/
bot-ladder rounds="1000" *args:
    cargo run -q --release --manifest-path server/Cargo.toml --bin lansgibbing-ladder -- --rounds {{rounds}} {{args}}

# Open a client window that connects straight to a server
client addr="127.0.0.1:7777" name=env_var("USER"):
    godot --path client -- --connect {{addr}} --name {{name}}

# Open a client window that watches a server instead of playing, e.g. next to `just dev 0`
spectate addr="127.0.0.1:7777" name="spectator":
    godot --path client -- --connect {{addr}} --name {{name}} --spectate

# Clients are named dev1, dev2, ... Extra args go to the server, e.g.
# `just dev 3 --map maps/duel.map`; bots fill the rest of a 4-player lobby
# (`--lobby 0` for none). Closing every window or Ctrl-C stops it all.
# Local playtest: build and start a server, then open CLIENTS windows that join it
dev clients="1" *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --manifest-path server/Cargo.toml
    pids=()
    trap 'kill "${pids[@]}" 2>/dev/null; wait 2>/dev/null' EXIT
    # Extra args come last, so their --lobby wins.
    server/target/debug/lansgibbing-server --bind 127.0.0.1:7777 --lobby 4 {{args}} & server=$!
    pids+=($server)
    # Wait for the admin page, which comes up just before the game port.
    for _ in $(seq 50); do
        kill -0 $server 2>/dev/null || { echo "server exited" >&2; exit 1; }
        curl -sf -o /dev/null http://127.0.0.1:7780/ && break
        sleep 0.1
    done
    echo "admin: http://127.0.0.1:7780/"
    clients=()
    for i in $(seq 1 {{clients}}); do
        # Tile 960x540 windows two to a row.
        x=$(( (i - 1) % 2 * 960 )); y=$(( (i - 1) / 2 * 560 ))
        godot --path client --windowed --resolution 960x540 --position $x,$y \
            -- --connect 127.0.0.1:7777 --name dev$i & clients+=($!)
        pids+=($!)
    done
    if (( ${#clients[@]} )); then
        wait "${clients[@]}" || true
    else
        wait $server
    fi

# Server unit + integration tests, then Godot bots against a live server
test:
    cargo test --manifest-path server/Cargo.toml
    just e2e

# Godot bots and the client against throwaway servers on ports 7790-7799
e2e:
    #!/usr/bin/env bash
    set -euo pipefail
    srv=server/target/debug/lansgibbing-server
    cargo build -q --manifest-path server/Cargo.toml
    pids=()
    trap 'kill "${pids[@]}" 2>/dev/null; rm -f "$big" "$lane" "$db" "$db-wal" "$db-shm" "$kicklog" "$maplog" "$smokelog"' EXIT
    # A ~50 KB map, so MapData reaches Godot in several ENet fragments. Every
    # tenth box has a colour.
    big=$(mktemp --suffix .map)
    db=$(mktemp -u --suffix .db)
    kicklog=$(mktemp)
    maplog=$(mktemp)
    smokelog=$(mktemp)
    {
        printf 'lansgibbing-map 1\nname big\nbounds -100 -100 100 100\nspawn 0 0 0 0\n'
        for i in $(seq 0 1999); do
            x=$((2 + i % 40 * 2)); z=$((2 + i / 40 * 2))
            echo "box $x 0 $z $x.5 1.25 $z.5$( ((i % 10 == 0)) && echo ' colour 3366cc')"
        done
    } > "$big"
    # A long empty room with a car, for the driving bots. The first player in
    # spawns at the north end, and the second at the south end, just behind
    # the car, which points north up the room at the first. Both spawns face
    # the wall behind them, so the bots' first walk keeps out of the car's way.
    lane=$(mktemp --suffix .map)
    printf 'lansgibbing-map 1\nname lane\nbounds -12 -30 12 30\nspawn 0 0 -24 0\nspawn 0 0 24 3.1416\nvehicle 0 0 16 0\n' > "$lane"
    $srv --bind 127.0.0.1:7799 --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7798 --map maps/duel.map --score-limit 1 --intermission 2 --lobby 0 --db "$db" --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7797 --map "$big" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7796 --lobby 0 --no-db --admin 127.0.0.1:8796 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7795 --map maps/duel.map --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7794 --map maps/ramps.map --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7793 --map "$lane" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    $srv --bind 127.0.0.1:7792 --map "$lane" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
    # The only server that adds bots of its own: one, which walks about.
    $srv --bind 127.0.0.1:7791 --map maps/duel.map --lobby 2 --bot-skill 1 --no-db --no-admin 2>/dev/null & pids+=($!)
    # A full game of good bots for the client's smoke test.
    $srv --bind 127.0.0.1:7790 --lobby 6 --bot-skill 8 --no-db --no-admin 2>/dev/null & pids+=($!)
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
    sleep 1
    {{bot}} --server 127.0.0.1:7798 --name shooter --shoot --round-end
    wait $victim

    # Colours: a chosen one is saved, and comes back on a join without one.
    {{bot}} --server 127.0.0.1:7798 --name painter --colour 336699 --expect-colour 336699
    {{bot}} --server 127.0.0.1:7798 --name Painter --expect-colour 336699

    {{bot}} --server 127.0.0.1:7797 --name big

    # The server's bot joins once someone's playing, and the game sees it.
    {{bot}} --server 127.0.0.1:7791 --name lonely --players 2

    # Up a ramp (a rotated box) onto a 2 m platform, jumping on the way, and
    # partway down the far side, with prediction exact all the way.
    {{bot}} --server 127.0.0.1:7794 --name climber --climb 1.99

    # Lag compensation: shots aimed 0.2 m behind a strafing target's centre
    # (the body is 0.3 m to each side), as the shooter sees it, all hit.
    # Without rewinding, most miss. The rifle takes five hits to kill.
    {{bot}} --server 127.0.0.1:7795 --name strafer --victim --strafe &
    victim=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7795 --name tracker --pickup rifle --shoot --trail 0.2 --accuracy 100
    wait $victim

    # Headshots: a pistol one kills, and every hit reports as one.
    {{bot}} --server 127.0.0.1:7795 --name target2 --victim &
    victim=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7795 --name headhunter --shoot --headshots
    wait $victim

    # Weapons: fetch the rifle, swap to the pistol and back, then hold fire:
    # five 20-damage body hits, two a second.
    {{bot}} --server 127.0.0.1:7795 --name target3 --victim &
    victim=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7795 --name rifleman --pickup rifle --shoot
    wait $victim

    # Rockets: fetch the launcher, swap to the pistol and back, and fire at a
    # player standing still. A direct hit kills.
    {{bot}} --server 127.0.0.1:7795 --name target4 --victim &
    victim=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7795 --name rocketeer --pickup rocket --shoot
    wait $victim

    # Vehicles: a bot gets into the car (which takes its colour), runs over a
    # player at the far end of the room, gets out and walks on, with
    # prediction exact on foot.
    {{bot}} --server 127.0.0.1:7793 --name pedestrian --victim &
    victim=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7793 --name driver --drive
    wait $victim

    # Shots from outside wreck a car, and it blows up with its rider inside.
    {{bot}} --server 127.0.0.1:7792 --name gunner --shoot-vehicle &
    gunner=$!
    sleep 1
    {{bot}} --server 127.0.0.1:7792 --name rider --ride
    wait $gunner

    # The web admin starts a round on the duel map with only the rifle. The
    # bot rebuilds the map, spawns there holding a rifle, and walks again.
    {{bot}} --server 127.0.0.1:7796 --name mapper --new-map duel --new-weapon rifle > "$maplog" &
    mapper=$!
    for _ in $(seq 100); do grep -q 'waiting for map' "$maplog" && break; sleep 0.1; done
    curl -sf -X POST -H 'HX-Request: true' -d 'map=duel&weapon=rifle' http://127.0.0.1:8796/new-round
    echo
    wait $mapper && cat "$maplog" || { cat "$maplog"; exit 1; }

    # Kick a Godot client from the web admin. It's the only player, so ID 0.
    {{bot}} --server 127.0.0.1:7796 --name kickme --expect-kick > "$kicklog" &
    kicked=$!
    for _ in $(seq 100); do grep -q 'waiting to be kicked' "$kicklog" && break; sleep 0.1; done
    curl -sf -X POST -H 'HX-Request: true' http://127.0.0.1:8796/kick/0
    echo
    wait $kicked && cat "$kicklog" || { cat "$kicklog"; exit 1; }

    # The game client itself, headless, among bots. Godot logs script errors
    # and carries on, so any in the output fail it too.
    godot --headless --path client --scene res://tests/smoke.tscn -- --connect 127.0.0.1:7790 --name smoke 2>&1 | tee "$smokelog"
    ! grep -qE '^(SCRIPT )?ERROR' "$smokelog" || { echo "smoke: errors above" >&2; exit 1; }

# Needs xvfb-run and ffmpeg. Vulkan renders on the GPU even under Xvfb; on
# OpenGL there Godot falls back to llvmpipe and manages about 24 fps.
# Record the scripted demo (client/demo/demo.gd on maps/demo.map) off screen to OUT
demo out="dist/demo.mp4":
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --manifest-path server/Cargo.toml
    out=$(realpath -m '{{out}}')
    work=$(mktemp -d)
    server/target/debug/lansgibbing-server --bind 127.0.0.1:7788 --map maps/demo.map \
        --score-limit 0 --time-limit 3600 --lobby 0 --bot-skill 4-7 --no-db --no-admin 2>/dev/null & server=$!
    trap 'kill $server 2>/dev/null; rm -rf "$work"' EXIT
    sleep 0.3
    xvfb-run -a -s "-screen 0 1280x720x24" godot --path client --rendering-driver vulkan --resolution 1280x720 \
        --position 0,0 --scene res://demo/demo.tscn -- --connect 127.0.0.1:7788 --name p0 \
        --bots "$PWD/server/target/debug/lansgibbing-bot" --record "$work"
    # Cut most of the black each clip starts with, and join them.
    clips=("$work"/clip*.mkv)
    inputs=() filter="" joined=""
    for i in "${!clips[@]}"; do
        inputs+=(-i "${clips[$i]}")
        filter+="[$i:v]trim=start=0.8,setpts=PTS-STARTPTS[c$i];"
        joined+="[c$i]"
    done
    mkdir -p "$(dirname "$out")"
    ffmpeg -loglevel error -y "${inputs[@]}" -filter_complex "${filter}${joined}concat=n=${#clips[@]}:v=1[v]" \
        -map "[v]" -c:v libx264 -preset slow -crf 20 -pix_fmt yuv420p -movflags +faststart "$out"
    echo "$out"

# PLAYERS AI bots play one round on maps/MAP.map while a spectator's camera
# circles the map (client/demo/record_map.gd). Extra args go to the server,
# after the recipe's own, e.g. `just record-map vale 16 dist/vale.mp4
# --spawn-weapon random`. Needs xvfb-run and ffmpeg, like `just demo`.
# Record a round of bots on a map off screen to OUT (default dist/MAP.mp4)
record-map map players="8" out="" *server_args:
    #!/usr/bin/env bash
    set -euo pipefail
    [[ -f 'maps/{{map}}.map' ]] || { echo "no maps/{{map}}.map" >&2; exit 1; }
    cargo build -q --manifest-path server/Cargo.toml
    out=$(realpath -m '{{ if out == "" { "dist/" + map + ".mp4" } else { out } }}')
    work=$(mktemp -d)
    server/target/debug/lansgibbing-server --bind 127.0.0.1:7787 --map 'maps/{{map}}.map' --lobby {{players}} \
        --no-db --no-admin {{server_args}} 2>/dev/null & server=$!
    trap 'kill $server 2>/dev/null; rm -rf "$work"' EXIT
    sleep 0.3
    xvfb-run -a -s "-screen 0 1280x720x24" godot --path client --rendering-driver vulkan --resolution 1280x720 \
        --position 0,0 --scene res://demo/record_map.tscn -- --connect 127.0.0.1:7787 --spectate --name camera \
        --players {{players}} --record "$work/take.mkv"
    mkdir -p "$(dirname "$out")"
    # Cut most of the black it starts with.
    ffmpeg -loglevel error -y -ss 0.8 -i "$work/take.mkv" -c:v libx264 -preset slow -crf 20 -pix_fmt yuv420p \
        -movflags +faststart "$out"
    echo "$out"

# Godot release version; export templates must match it exactly
godot_version := "4.7.2"

# Build release archives for Linux and Windows into dist/VERSION/. Takes the
# version as an argument or from $VERSION, e.g. `just release 1.2.3`.
release version=env_var_or_default("VERSION", ""):
    #!/usr/bin/env bash
    set -euo pipefail
    version='{{version}}'
    if [[ -z "$version" ]]; then
        echo "give a version: 'just release 1.2.3' or VERSION=1.2.3 just release" >&2
        exit 1
    fi
    if ! [[ "$version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+)(-[0-9A-Za-z.-]+)?$ ]]; then
        echo "version must look like 1.2.3 or 1.2.3-rc.1, got '$version'" >&2
        exit 1
    fi
    # Windows file versions are four numbers.
    file_version="${BASH_REMATCH[1]}.${BASH_REMATCH[2]}.${BASH_REMATCH[3]}.0"
    templates="${XDG_DATA_HOME:-$HOME/.local/share}/godot/export_templates/{{godot_version}}.stable"
    for t in linux_release.x86_64 windows_release_x86_64.exe; do
        [[ -f "$templates/$t" ]] || { echo "missing $templates/$t; run 'just export-templates'" >&2; exit 1; }
    done
    command -v x86_64-w64-mingw32-gcc >/dev/null || { echo "missing x86_64-w64-mingw32-gcc; install mingw-w64-gcc" >&2; exit 1; }

    root=$PWD
    out="$root/dist/$version"
    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    rm -rf "$out"
    mkdir -p "$out"

    echo "== server"
    # The bundled SQLite calls Windows APIs that older mingw headers (Ubuntu
    # 22.04's) hide unless told the target is newer than XP. Rust's
    # windows-gnu target needs Windows 10 anyway.
    for target in x86_64-unknown-linux-gnu x86_64-pc-windows-gnu; do
        VERSION="$version" CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
            CFLAGS_x86_64_pc_windows_gnu=-D_WIN32_WINNT=0x0A00 \
            cargo build -q --release --locked --manifest-path server/Cargo.toml --target "$target"
    done

    echo "== client"
    # Export from a copy with the version stamped in, so the tree stays clean.
    cp -r client "$work/client"
    rm -rf "$work/client/.godot"
    sed -i "s|^config/name=\"LANsgibbing\"|&\nconfig/version=\"$version\"|" "$work/client/project.godot"
    sed -i "s|^application/file_version=.*|application/file_version=\"$file_version\"|; s|^application/product_version=.*|application/product_version=\"$file_version\"|" "$work/client/export_presets.cfg"
    godot --headless --path "$work/client" --import >/dev/null 2>&1
    for platform in linux windows; do
        name="lansgibbing-$version-$platform-x86_64"
        mkdir -p "$work/$name"
        if [[ $platform == linux ]]; then
            preset=Linux; client=lansgibbing; bin=server/target/x86_64-unknown-linux-gnu/release; exe=
        else
            preset=Windows; client=lansgibbing.exe; bin=server/target/x86_64-pc-windows-gnu/release; exe=.exe
        fi
        log="$work/export-$platform.log"
        if ! godot --headless --path "$work/client" --export-release "$preset" "$work/$name/$client" >"$log" 2>&1 \
            || [[ ! -s "$work/$name/$client" ]]; then
            cat "$log" >&2
            echo "Godot export for $preset failed" >&2
            exit 1
        fi
        cp "$bin/lansgibbing-server$exe" "$bin/lansgibbing-bot$exe" "$work/$name/"
        cp -r maps README.md "$work/$name/"
        if [[ $platform == linux ]]; then
            tar -C "$work" -czf "$out/$name.tar.gz" "$name"
        else
            (cd "$work" && bsdtar -a -cf "$out/$name.zip" "$name")
        fi
    done
    (cd "$out" && sha256sum lansgibbing-* > SHA256SUMS)
    echo "== dist/$version"
    ls -lh "$out"

# Download and verify the Godot export templates `just release` needs (Linux and Windows only)
export-templates:
    #!/usr/bin/env bash
    set -euo pipefail
    v={{godot_version}}
    dest="${XDG_DATA_HOME:-$HOME/.local/share}/godot/export_templates/$v.stable"
    base="https://github.com/godotengine/godot/releases/download/$v-stable"
    tpz="Godot_v$v-stable_export_templates.tpz"
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    curl -fL --progress-bar -o "$tmp/$tpz" "$base/$tpz"
    curl -fsSL -o "$tmp/SHA512-SUMS.txt" "$base/SHA512-SUMS.txt"
    (cd "$tmp" && grep " $tpz\$" SHA512-SUMS.txt | sha512sum -c -)
    mkdir -p "$dest"
    bsdtar -xf "$tmp/$tpz" -C "$dest" --strip-components 1 \
        templates/version.txt templates/linux_release.x86_64 templates/linux_debug.x86_64 \
        templates/windows_release_x86_64.exe templates/windows_debug_x86_64.exe
    ls -lh "$dest"

# Re-export a map scene from client/maps_src to maps/
export-map name="arena":
    godot --headless --path client --script res://tools/export_map.gd -- res://maps_src/{{name}}.tscn {{justfile_directory()}}/maps/{{name}}.map

# Re-export models from client/models_src/NAME.blend to client/models/NAME.glb;
# every model when no names are given, e.g. `just export-models pistol rifle`
export-models *names:
    #!/usr/bin/env bash
    set -euo pipefail
    names=({{names}})
    (( ${#names[@]} )) || names=($(cd client/models_src && ls *.blend | sed 's/\.blend$//'))
    for n in "${names[@]}"; do
        blender -b -q client/models_src/$n.blend --python client/tools/export_model.py -- client/models/$n.glb
    done
