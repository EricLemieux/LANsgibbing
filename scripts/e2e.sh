#!/usr/bin/env bash
set -euo pipefail
srv=server/target/debug/lansgibbing-server
# Usage: scripts/e2e.sh. Run from the repo root; `just e2e` does.
cd "$(dirname "$0")/.."
bot() { godot --headless --path client --script res://tests/bot.gd -- "$@"; }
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
$srv --bind 127.0.0.1:7799 --spawn-weapon pistol --mode free-for-all --map maps/shipment.map --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7798 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/duel.map --score-limit 1 --intermission 2 --lobby 0 --db "$db" --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7797 --spawn-weapon pistol --mode free-for-all --map "$big" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7796 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/arena.map --maps server/tests/maps --lobby 0 --no-db --admin 127.0.0.1:8796 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7795 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/duel.map --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7794 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/ramps.map --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7793 --spawn-weapon pistol --mode free-for-all --map "$lane" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
$srv --bind 127.0.0.1:7792 --spawn-weapon pistol --mode free-for-all --map "$lane" --lobby 0 --no-db --no-admin 2>/dev/null & pids+=($!)
# The only server that adds bots of its own: one, which walks about.
$srv --bind 127.0.0.1:7791 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/duel.map --lobby 2 --bot-skill 1 --no-db --no-admin 2>/dev/null & pids+=($!)
# A full game of good bots for the client's smoke test, on a map with hulls
# as well as boxes, so the client draws both.
$srv --bind 127.0.0.1:7790 --spawn-weapon pistol --mode free-for-all --map server/tests/maps/ramps.map --lobby 6 --bot-skill 8 --no-db --no-admin 2>/dev/null & pids+=($!)
for port in $(seq 7790 7799); do scripts/wait-udp.sh "$port"; done

bot --server 127.0.0.1:7799 --name ada
bot --server 127.0.0.1:7799 --bad-version
bot --server 127.0.0.1:7799 --name one --players 2 --hold 2 &
first=$!
sleep 0.3
bot --server 127.0.0.1:7799 --name two --players 2
wait $first

bot --server 127.0.0.1:7798 --name target --victim &
victim=$!
sleep 1
bot --server 127.0.0.1:7798 --name shooter --shoot --round-end
wait $victim

# Colours: a chosen one is saved for the player's ID, and comes back on a
# join without one, under another name.
painter=00000000-0000-4000-8000-0000000000a1
bot --server 127.0.0.1:7798 --name painter --id $painter --colour 336699 --expect-colour 336699
bot --server 127.0.0.1:7798 --name artist --id $painter --expect-colour 336699

bot --server 127.0.0.1:7797 --name big

# The server's bot joins once someone's playing, and the game sees it.
bot --server 127.0.0.1:7791 --name lonely --players 2

# Up a ramp (a wedge-shaped hull) onto a 2 m platform, jumping on the way,
# and partway down the far side (a rotated box), with prediction exact all
# the way.
bot --server 127.0.0.1:7794 --name climber --climb 1.99

# Lag compensation: shots aimed 0.2 m behind a strafing target's centre
# (the body is 0.3 m to each side), as the shooter sees it, all hit.
# Without rewinding, most miss. The rifle takes five hits to kill.
bot --server 127.0.0.1:7795 --name strafer --victim --strafe &
victim=$!
sleep 1
bot --server 127.0.0.1:7795 --name tracker --pickup rifle --shoot --trail 0.2 --accuracy 100
wait $victim

# Headshots: a pistol one kills, and every hit reports as one.
bot --server 127.0.0.1:7795 --name target2 --victim &
victim=$!
sleep 1
bot --server 127.0.0.1:7795 --name headhunter --shoot --headshots
wait $victim

# Weapons: fetch the rifle, swap to the pistol and back, then hold fire:
# five 20-damage body hits, two a second.
bot --server 127.0.0.1:7795 --name target3 --victim &
victim=$!
sleep 1
bot --server 127.0.0.1:7795 --name rifleman --pickup rifle --shoot
wait $victim

# Rockets: fetch the launcher, swap to the pistol and back, and fire at a
# player standing still. A direct hit kills.
bot --server 127.0.0.1:7795 --name target4 --victim &
victim=$!
sleep 1
bot --server 127.0.0.1:7795 --name rocketeer --pickup rocket --shoot
wait $victim

# Vehicles: a bot gets into the car (which takes its colour), runs over a
# player at the far end of the room, gets out and walks on, with
# prediction exact on foot.
bot --server 127.0.0.1:7793 --name pedestrian --victim &
victim=$!
sleep 1
bot --server 127.0.0.1:7793 --name driver --drive
wait $victim

# Shots from outside wreck a car, and it blows up with its rider inside.
bot --server 127.0.0.1:7792 --name gunner --shoot-vehicle &
gunner=$!
sleep 1
bot --server 127.0.0.1:7792 --name rider --ride
wait $gunner

# The web admin starts a round on the duel map with only the rifle. The
# bot rebuilds the map, spawns there holding a rifle, and walks again.
bot --server 127.0.0.1:7796 --name mapper --new-map duel --new-weapon rifle > "$maplog" &
mapper=$!
for _ in $(seq 100); do grep -q 'waiting for map' "$maplog" && break; sleep 0.1; done
curl -sf -X POST -H 'HX-Request: true' -d 'map=duel&weapon=rifle' http://127.0.0.1:8796/new-round
echo
wait $mapper && cat "$maplog" || { cat "$maplog"; exit 1; }

# Kick a Godot client from the web admin. It's the only player, so ID 0.
bot --server 127.0.0.1:7796 --name kickme --expect-kick > "$kicklog" &
kicked=$!
for _ in $(seq 100); do grep -q 'waiting to be kicked' "$kicklog" && break; sleep 0.1; done
curl -sf -X POST -H 'HX-Request: true' http://127.0.0.1:8796/kick/0
echo
wait $kicked && cat "$kicklog" || { cat "$kicklog"; exit 1; }

# The game client itself, headless, among bots. Godot logs script errors
# and carries on, so any in the output fail it too.
godot --headless --path client --scene res://tests/smoke.tscn -- --connect 127.0.0.1:7790 --name smoke 2>&1 | tee "$smokelog"
! grep -qE '^(SCRIPT )?ERROR' "$smokelog" || { echo "smoke: errors above" >&2; exit 1; }
