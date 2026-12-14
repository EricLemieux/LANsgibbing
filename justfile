set shell := ["bash", "-cu"]

# No web admin password for local runs. Unset, the server makes one up and
# prints it; export your own to override this.
export LANSGIBBING_ADMIN_PASSWORD := env_var_or_default("LANSGIBBING_ADMIN_PASSWORD", "")

# List the recipes
default:
    @just --list

# Run the game server; pass options through, e.g. `just server --map maps/dust2.map`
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

# Walk maps/NAME.map alone with no server, to get a feel for its size (the Map tab's Walk button does the same for the open scene)
walk name:
    godot --path client --scene res://game/walk.tscn -- --map {{justfile_directory()}}/maps/{{name}}.map

# Open a client window that watches a server instead of playing, e.g. next to `just dev 0`
spectate addr="127.0.0.1:7777" name="spectator":
    godot --path client -- --connect {{addr}} --name {{name}} --spectate

# Clients are named dev1, dev2, ..., each with an ID of its own, since they
# share one settings file. Extra args go to the server, e.g.
# `just dev 3 --map maps/dust2.map`; bots fill the rest of a 4-player lobby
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
            -- --connect 127.0.0.1:7777 --name dev$i --id $(printf '00000000-0000-4000-8000-%012d' $i) & clients+=($!)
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
    scripts/e2e.sh

# Needs xvfb-run and ffmpeg. Vulkan renders on the GPU even under Xvfb; on
# OpenGL there Godot falls back to llvmpipe and manages about 24 fps. Each map
# is a round of AI bots that client/demo/demo.gd spectates, filming the shots
# it lists for that map; its cuts.txt says which parts of the recording to keep.
# Record the trailer (bots on vale, shipment, dust2 and medina) off screen to OUT
demo out="dist/demo.mp4":
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build -q --manifest-path server/Cargo.toml
    out=$(realpath -m '{{out}}')
    work=$(mktemp -d)
    server=
    trap '[[ -n $server ]] && kill $server 2>/dev/null; rm -rf "$work"' EXIT
    # Map, bots, then any more server options.
    maps=("vale 16" "shipment 8 --spawn-weapon pistol" "dust2 12" "medina 16")
    calc() { awk "BEGIN { printf \"%.3f\", $* }"; }
    inputs=() n=0 total=0
    for i in "${!maps[@]}"; do
        read -r map players opts <<<"${maps[$i]}"
        dir="$work/$i"
        mkdir "$dir"
        server/target/debug/lansgibbing-server --bind 127.0.0.1:7788 --map "maps/$map.map" --lobby "$players" \
            --bot-skill 5-9 --score-limit 0 --time-limit 3600 --no-db --no-admin $opts 2>/dev/null & server=$!
        scripts/wait-udp.sh 7788 $server
        xvfb-run -a -s "-screen 0 1920x1080x24" godot --path client --rendering-driver vulkan --resolution 1920x1080 \
            --position 0,0 --scene res://demo/demo.tscn -- --connect 127.0.0.1:7788 --spectate --name camera \
            --players "$players" --record "$dir"
        kill $server; wait $server 2>/dev/null || true; server=
        # The recording starts at this Unix time; each cut is in Unix times.
        start=$(rg -o -m1 'start: ([0-9.]+)' -r '$1' "$dir/ffmpeg.log")
        while read -r _ from to; do
            inputs+=(-ss "$(calc "$from - $start")" -to "$(calc "$to - $start")" -i "$dir/take.mkv")
            total=$(calc "$total + $to - $from")
            n=$((n + 1))
        done < <(sort -n "$dir/cuts.txt")
    done
    joined=""
    for ((i = 0; i < n; i++)); do joined+="[$i:v]"; done
    mkdir -p "$(dirname "$out")"
    ffmpeg -loglevel error -y "${inputs[@]}" -filter_complex \
        "${joined}concat=n=$n:v=1,fade=t=in:d=0.3,fade=t=out:st=$(calc "$total - 1"):d=1[v]" \
        -map "[v]" -c:v libx264 -preset slow -crf 20 -pix_fmt yuv420p -movflags +faststart "$out"
    printf '%s (%.1f s)\n' "$out" "$total"

# PLAYERS AI bots play one round on maps/MAP.map while a spectator's camera
# circles the map (client/demo/record_map.gd), or with --pov (anywhere after
# MAP) rides with one bot at a time, through its eyes. Other extra args go to
# the server, after the recipe's own, e.g. `just record-map vale 16
# dist/vale.mp4 --spawn-weapon random`. Needs xvfb-run and ffmpeg, like
# `just demo`.
# Record a round of bots on a map off screen to OUT (default dist/MAP.mp4, or dist/MAP-pov.mp4 with --pov)
record-map map players="8" out="" *server_args:
    #!/usr/bin/env bash
    set -euo pipefail
    [[ -f 'maps/{{map}}.map' ]] || { echo "no maps/{{map}}.map" >&2; exit 1; }
    # --pov can come anywhere, even where PLAYERS or OUT would be, so sort the
    # args by what they look like: a number is PLAYERS, the first other word
    # before any option is OUT, and the rest go to the server.
    pov=() players="" out="" server_args=()
    for arg in {{quote(players)}} {{quote(out)}} {{server_args}}; do
        if [[ $arg == --pov ]]; then pov=(--pov)
        elif (( ${#server_args[@]} )) || [[ $arg == -* ]]; then server_args+=("$arg")
        elif [[ -z $players && $arg =~ ^[0-9]+$ ]]; then players=$arg
        elif [[ -z $out && -n $arg ]]; then out=$arg
        elif [[ -n $arg ]]; then server_args+=("$arg")
        fi
    done
    players=${players:-8}
    out=$(realpath -m "${out:-dist/{{map}}${pov:+-pov}.mp4}")
    cargo build -q --manifest-path server/Cargo.toml
    work=$(mktemp -d)
    server/target/debug/lansgibbing-server --bind 127.0.0.1:7787 --map 'maps/{{map}}.map' --lobby "$players" \
        --no-db --no-admin "${server_args[@]}" 2>/dev/null & server=$!
    trap 'kill $server 2>/dev/null; rm -rf "$work"' EXIT
    scripts/wait-udp.sh 7787 $server
    xvfb-run -a -s "-screen 0 1280x720x24" godot --path client --rendering-driver vulkan --resolution 1280x720 \
        --position 0,0 --scene res://demo/record_map.tscn -- --connect 127.0.0.1:7787 --spectate --name camera \
        --players "$players" "${pov[@]}" --record "$work/take.mkv"
    mkdir -p "$(dirname "$out")"
    # Cut most of the black it starts with.
    ffmpeg -loglevel error -y -ss 0.8 -i "$work/take.mkv" -c:v libx264 -preset slow -crf 20 -pix_fmt yuv420p \
        -movflags +faststart "$out"
    echo "$out"

# Godot release version; export templates must match it exactly
godot_version := "4.7.2"

# Takes the version as an argument or from $VERSION, e.g. `just release 1.2.3`.
# The work is in scripts/release.sh.
# Build release archives for Linux and Windows into dist/VERSION/
release version=env_var_or_default("VERSION", ""):
    GODOT_VERSION={{godot_version}} scripts/release.sh '{{version}}'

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
export-map name:
    godot --headless --path client --script res://tools/export_map.gd -- res://maps_src/{{name}}.tscn {{justfile_directory()}}/maps/{{name}}.map

# Every sound when no names are given, e.g. `just sounds pistol explosion`
# Synthesise sound effects into client/sounds/NAME.ogg (needs numpy, scipy and ffmpeg)
sounds *names:
    python3 client/tools/make_sounds.py {{names}}

# Every model when no names are given, e.g. `just export-models pistol rifle`
# Re-export models from client/models_src/NAME.blend to client/models/NAME.glb
export-models *names:
    #!/usr/bin/env bash
    set -euo pipefail
    names=({{names}})
    (( ${#names[@]} )) || names=($(cd client/models_src && ls *.blend | sed 's/\.blend$//'))
    for n in "${names[@]}"; do
        blender -b -q client/models_src/$n.blend --python client/tools/export_model.py -- client/models/$n.glb
    done
