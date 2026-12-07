# LANsgibbing

A small multiplayer FPS for playing over a LAN. The name mashes up LANsgiving,
a LAN party over Thanksgiving, and gibbing, which is what old-school shooters
call blowing a player into chunks.

The Godot 4 client talks to an authoritative Rust server over ENet.
`protocol/PROTOCOL.md` is the wire format and the simulation rules both sides
follow.

## Running

```
just server                      # 0.0.0.0:7777, maps/shipment.map, data/lansgibbing.db,
                                 # admin at http://127.0.0.1:7780/
just client 192.168.1.20:7777 ada
just dev                         # local playtest: server + a client window,
                                 # and 3 bots to make 4 players
just dev 4 --map maps/dust2.map  # 4 clients; extra args go to the server
just bots --count 3 192.168.1.20:7777   # 3 bots that join a server from here
just bot-ladder                  # rate each bot skill by Elo over 1000 bot-only rounds
just test                        # Rust tests, then Godot bots against live servers
just demo                        # record the scripted demo video to dist/demo.mp4
```

`just server --help` lists the server options: map, score and time limits,
intermission length, weapons, the database path, the admin address, the
folder of maps the admin can switch to, and how many bots to play with and
how good they are.

`just demo` runs `client/demo/demo.gd` on `maps/demo.map` in an off-screen
X server and records about 20 seconds of it with ffmpeg. One player gets into
a car and lands it on another off a ramp. That player comes back with a rocket
launcher and blows up the next car, then turns round and takes a sniper round
to the head from the player holding the camera. It needs `xvfb-run`, `ffmpeg`
and a GPU with Vulkan; without one Godot renders in software at about 24 fps.
The script walks its players to fixed marks, so moving anything on that map
means moving the marks too.

## Making maps

Maps start as Godot scenes in `client/maps_src/`. Open the client in the
editor (`godot -e --path client`) and pick the Map tab at the top, beside 2D,
3D and Script. With a map scene open, the tab has three parts:

- On the left, a palette adds a block, a ramp, a spawn, a health pack, a
  barrel, a spawner for each weapon (or a random one) and a car spawner, on whatever surface is in the
  middle of the view. Spawns, cars and ramps face away from the camera.
- In the middle, a 3D view. Click selects, Shift+click adds to the
  selection, and dragging a node slides it along the floor. Q, W, E and R
  pick select, move, rotate and resize. Resize drags a block's faces, and
  Alt moves both faces at once. Moves snap to 0.5 m and turns to 15°. Y
  turns snapping off, and Ctrl flips it during a drag. The middle button
  orbits, Shift+middle pans, the wheel zooms, and holding the right button
  flies with WASD. F frames the selection, and Top looks straight down.
- On the right, the numbers the map file keeps for the selected node: its
  position, a block's size and yaw, pitch and roll, a spawn's facing, or a
  spawner's weapon or vehicle.

Spawns show as a player-sized box with an arrow the way players face,
weapon spawners as their pad, health packs as the red plus players see, and
barrels as their red cylinder. The dark floor is the play area the map gets,
which is the X and Z extent of all the blocks.

Saving the scene writes `maps/NAME.map`, unless Export on save is unticked.
`just export-map NAME` does the same from the command line. With no map
scene open, the tab lists the ones in `client/maps_src/` and starts new
ones: a 30 m walled square with a spawn at each end, which plays as it is.
Undo, the Scene dock and the inspector all work as usual. For anything else,
like renaming or regrouping nodes, the 3D tab edits the same scene with the
same selection.

Blueprints are pieces for reuse across maps, like a building or a stack of
crates. Select the blocks, type a name under Blueprints in the palette and
click Save selection. That writes `client/maps_src/blueprints/NAME.tscn` and
puts a copy of it where the blocks were. Every blueprint is listed in the
palette, and clicking one adds a copy. A copy moves and turns as one piece.
To change every copy at once, open the blueprint with the pencil beside it
(or Open blueprint on a selected copy), edit it like a map and save it.
Saving re-exports every map that uses it. Unlink turns one copy back into
plain blocks that belong to that map.

## Releases

```
just export-templates            # once: Godot export templates for Linux and Windows
just release 1.2.3               # or VERSION=1.2.3 just release
```

This builds `dist/1.2.3/` with a Linux `.tar.gz`, a Windows `.zip` and
`SHA256SUMS`. Each archive has the client, the server, `lansgibbing-bot`,
`maps/` and this README.
The version goes into the server (`lansgibbing-server --version`, the admin page,
match records), the client's menu title, and the Windows exe's file version.
Building needs `mingw-w64-gcc` and the Rust `x86_64-pc-windows-gnu` target for
the Windows server. There's no web build: browsers can't use ENet's UDP.

Pushing a tag like `v1.2.3` (or `v1.2.3-rc.1`, marked as a prerelease) runs
`.github/workflows/release.yml`, which builds on Ubuntu 22.04 and attaches the
archives to a GitHub release for the tag.

## Layout

| Path | What's there |
|---|---|
| `protocol/PROTOCOL.md` | Wire format, shared constants, movement, collision and round rules |
| `server/` | Rust server: `sim` (world), `vehicle` (vehicle physics), `game` + `mode` (rounds), `map`, `server` (ENet + tick loop), `persist` + `rating` (SQLite), `admin` (web admin), `bot` (bots, and `lansgibbing-bot` to run them on their own) |
| `client/` | Godot project: `net/` (connection, codec, map, movement), `game/` (scene, prediction, interpolation), `tests/bot.gd`, `demo/` (the scripted demo), `addons/map_editor/` (the editor's Map tab) |
| `client/maps_src/` | Map scenes for the Godot editor; saving one, or `just export-map NAME`, writes `maps/NAME.map`. `blueprints/` holds pieces maps share |
| `maps/` | Map files the server loads |
| `spike/` | The original Godot-to-rusty_enet compatibility spike |

## Players and ratings

Players have no accounts or passwords: a player's name (ignoring ASCII case) is
their identity, and two people can't be in the game under one name at once. That
suits a LAN, where nobody needs to prove who they are.

Players pick a model colour in the connect menu, and the client remembers it.
The server saves each name's colour too, so a player on a new machine who
hasn't picked one gets their saved colour back.

Players are a box body with a ball head, and those are also the hitboxes. A
head hit does twice a body hit's damage. White eyes on the head show which way
a player faces; they're only drawn, so shots pass through them.

The server keeps a SQLite database (`--db`, default `data/lansgibbing.db`; `--no-db`
turns it off). A worker thread owns the connection, so the game loop never waits
on it. The database holds:

- `players`: each name ever seen, with first and last seen times.
- `ratings`: per player and mode, the rating plus rounds, wins, kills, deaths,
  shots, hits and headshots.
- `matches` and `match_players`: one row per finished round, and one per player
  present at its end, with their score, shots, hits, headshots and rating
  before and after.

Shots, hits and headshots count hitscan weapons only (pistol, rifle, sniper
and vehicle guns). A rocket isn't a shot, even when it kills.

Ratings use free-for-all Elo (`server/src/rating.rs`). Everyone starts at 1000.
At the end of a round, each pair of players present counts as one game, which
the higher score wins (equal scores draw). Each player's change is K = 32 times
their average result against expectation. A round's results and rating changes
are written in one transaction, so a crash loses at most the round in progress.
Players who leave before a round ends aren't recorded for it.

The schema version lives in SQLite's `user_version`. Migrations in
`server/src/persist.rs` run at startup, and the server refuses a database newer
than itself.

## Weapons

| Weapon | Body | Head | Fires |
|---|---|---|---|
| pistol | 50 | 100 | once per click, at most 3.75 times a second |
| rifle | 20 | 40 | 5 times a second while held |
| sniper | 100 | 200 | once per click, then waits 2 s |
| rocket | 500 | 500 | once a second while held |

The rocket launcher fires rockets that fly at 25 m/s and blow up on whatever
they hit. A direct hit does 500, enough to destroy a car and everyone in it.
The blast hurts everyone within 3.5 m, you included, from 500 at its heart
down to nothing at the edge, unless a wall is in the way. That kills anyone
within 2.8 m, so a near miss is enough. People inside a car are safe from
the blast itself; the car takes the damage.
Medina has one in each caravanserai and one on the terrace bridge.

Players hold two weapons and spawn with a pistol. Weapons lie on pads around
the map and come back 10 s after someone takes one. Walk up to one and press
E to pick it up. It fills your empty slot, or replaces the weapon in your
hand, which is lost. You can't pick up a weapon you already have. Q or the
mouse wheel swaps between your two. Each weapon keeps its own wait, so
swapping away from the sniper and back doesn't reload it any faster. Hold
right click to zoom in.

On a gamepad the left stick moves, the right stick looks, the right trigger
fires, the left trigger zooms, A jumps, X picks up (or gets in or out of a
vehicle), Y swaps and Back shows the scores.

Maps place weapons with `weapon X Y Z [NAME]` lines. A line without a name
gives a random weapon each time it fills. In a map scene, add one from the
Map tab's palette (see Making maps) or with Add Node > WeaponSpawner, put
it where the weapon should lie, and pick the weapon (or Random) from the
Weapon dropdown. The editor shows the choice above the marker. Saving the
scene, or `just export-map NAME`, writes the lines.

The server picks the weapons in a game:

```
just server --weapons rifle,sniper           # spawn with a rifle, the first listed
just server --weapons sniper --spawn-weapon none
```

Random spawners pick from `--weapons`, and spawners for any other weapon
stay empty. Players spawn holding `--spawn-weapon`, which defaults to the
first of `--weapons`. The web admin can change the weapons for a new round.

## Health packs

A red plus is a health pack. Walk into one while you're hurt and you're
back to 100 health, with a green flash. At full health you walk straight
through and leave it for someone else. A pack comes back 20 s after it's
taken, and every pack is back at the start of a round.

Maps place them with `health X Y Z` lines, where X Y Z is the floor under
the plus. In a map scene, add one from the Map tab's palette or with Add
Node > HealthPack, and put it where it should sit. Saving the scene, or
`just export-map NAME`, writes the lines.

## Barrels

A red cylinder, a metre tall, is an explosive barrel. Shoot it for 50
damage (one pistol shot, three from the rifle) and it blows up like a
rocket: anyone within about 2.8 m dies, and its blast sets off other
barrels nearby, a tick later each, so a row of them goes off in turn. The
kills are yours, or a suicide if you were too close. You can walk through
a barrel, and so can vehicles, but shots and rockets stop at it. A barrel
comes back 30 s after it blows up, and every barrel is back at the start
of a round.

Maps place them with `barrel X Y Z` lines, where X Y Z is the floor under
the barrel. In a map scene, add one from the Map tab's palette or with Add
Node > Barrel.

## Vehicles

There are cars, tanks and planes. Vale has all three: six cars, two tanks
and two planes. Medina gives each team two cars and a tank to take down its
streets. Walk up to a vehicle and press E (X on a
gamepad) to get in. If a weapon is nearer, E takes the weapon instead. The
first one in drives, and anyone else who gets in rides along. There's no
limit. E gets you out beside it. When the driver gets out, the next one in
takes the wheel.

Driving a car, W drives, S brakes and then reverses, A and D steer, and the
mouse turns the camera around the car. On a gamepad the right trigger
drives, the left trigger reverses and the left stick steers.

A tank drives the same way but slower, and A and D turn it on the spot. Its
turret follows the mouse, and clicking fires a rocket where the crosshair
is, one every 3 seconds. It has 1500 health, so it takes three direct
rocket hits.

A plane needs a run-up. Hold W down the runway and pull the mouse up once
it's moving fast. In the air it turns toward wherever you look and banks
into the turn. A and D roll it, S slows it down (and brakes it on the
ground), and with neither W nor S held it cruises. Clicking fires a gun on
each wing, as fast as a rifle. The guns point where the nose does, which the
`( )` marker shows while the nose catches up with the crosshair. It has
only 300 health. Fly it near the edge of the map and it turns back on its
own. Jump out in the air and you fall, but there's no fall damage, so you
land unhurt. An empty plane glides down and lands itself.

On a gamepad, a tank's or plane's gun fires from the right bumper, since
the right trigger drives.

Vehicles are grey until someone drives them, then take the driver's
colour. They fly off ramps, land on their wheels or roll onto their roof,
where they stay. Nobody inside can be shot, and nobody can shoot their own
weapons from inside. Shots hit the vehicle instead. Hitting a wall faster
than 10 m/s (36 km/h) damages it too. When a vehicle runs out of health it
explodes, killing everyone inside, and comes back at its spawner 15 s
later. A vehicle going 6 m/s (about 22 km/h) or faster kills anyone on foot
it hits, which the kill feed shows as roadkill. Slower ones pass through
people.

Maps place vehicles with `vehicle X Y Z YAW [KIND]` lines, X Y Z being the
ground under the vehicle's centre and KIND `car` (the default), `tank` or
`plane`. In a map scene, add one from the Map tab's palette or with Add
Node > VehicleSpawner, pick its kind in the inspector, and turn it about Y
to aim it. The editor draws the vehicle's outline.

## Bots

Bots make up the numbers when there aren't enough people. While at least
one person is playing, the server adds bots until there are 8 players
(`--lobby`), and
drops one each time a person joins. A person who joins a full game takes a
bot's place. When the last person leaves, the bots leave too. `--lobby 0`
turns them off.

```
just server --lobby 4 --bot-skill 6-10   # up to 4 players, bots of skill 6 to 10
just bots --count 2 192.168.1.20:7777     # 2 more bots, from another machine
```

Each bot picks a name ending in "(bot)" and a random colour. Nobody else
may use a name that ends that way. Bots have no rating and aren't saved:
a round's record and the rating changes leave them out, so a game against
bots doesn't move anyone's rating.

Skill runs from 0 to 10. The server picks each bot's skill at random from
`--bot-skill` (default 3-8) when it joins, and again at the start of every
round, so a game mixes good bots and bad ones. One number, like
`--bot-skill 10`, makes them all the same.

| Skill | Plays like this |
|---|---|
| 0 | Stands still: target practice |
| 1 | Walks about and never shoots |
| 2 | Stands and shoots once it notices you, nearly a second later, and mostly misses |
| 3 | Also hears shots, picks up better weapons and swaps between them, and goes for a health pack when down to 60 health |
| 4 to 6 | Strafes, keeps its distance, hunts people it's heard or lost sight of, and won't blow itself up with a rocket. From 5 it leads rockets |
| 7 to 9 | Hops about in fights and swaps off a sniper while it waits to fire again |
| 10 | About as good as a person: reacts in a quarter of a second, and aims for the head |

Aim gets better and faster all the way up, and so does how often a bot
goes for the head.

### Rating the bots

`just bot-ladder` plays rounds of free-for-all between bots only and rates
each skill level by Elo, the same way the server rates people. The rounds
run in memory with no network, eight or so at a time, so 1000 rounds of 4
bots take under a minute on 8 cores. Each round picks 4 different skills
from 0 to 10 and either shipment or dust2, and plays to 20
kills or 10 minutes.

```
just bot-ladder                              # 1000 rounds
just bot-ladder 300 --players 8 --maps vale  # 300 rounds of 8 bots on vale
just bot-ladder 0                            # play nothing, just export again
just bot-ladder 0 --help                     # every option
```

The rounds go into their own database, `data/bot-ladder.db`, with the
server's schema. The bot for skill 7 is the player `skill 7 (bot)`. Ratings
carry on from one run to the next; `--fresh` starts over. After the rounds
it prints a table of ratings, accuracy and headshots, and writes three CSV
files to `dist/bot-ladder/` for graphing:

- `rounds.csv`: a row per player per round, with the map, the round's
  length, score, kills, deaths, shots, hits, headshots and rating before and
  after.
- `elo.csv`: a row per round, from round 0 before any were played, and a
  column per skill with its rating after that round. A skill that sat a
  round out keeps its rating, so each column is a line on a graph.
- `skills.csv`: each skill's totals, final rating, accuracy and share of
  hits that were headshots.

Skills 0 and 1 never shoot, so they never win and keep sinking for as long
as the ladder runs. Every other level settles between them and skill 10. A bot turns toward its target as fast as its skill
allows, and its aim wobbles by an amount it doesn't know about. It fires
once it thinks it's on target, so the wobble decides whether it hits.

Bots don't cheat. Each is a client like the game: it connects over ENet,
gets the same messages, and sends one input per tick. It only sees people
in front of it with nothing in the way. It finds its way around with a
grid of standing spots worked out from the map, joined wherever the game's
own movement rules can walk, step, drop or jump from one spot to the next,
so it climbs ramps and stairs and jumps onto boxes. Bots don't drive vehicles.

The server runs its bots on threads of their own: 7 bots cost about 4% of
one core in a release build. `lansgibbing-bot` runs bots on their own,
against any server; they play at the skill that server picks, and count
toward its lobby like people do, so the server drops one of its own bots
for each.

## Web admin

The server runs a small web admin (axum, with htmx bundled into the binary) at
`--admin`, default `127.0.0.1:7780`. `--no-admin` turns it off.

- **Live** refreshes every second. It shows the map, round phase, time left and
  every connected player with score, rating, ping and address (or, for a
  bot, its skill). Its buttons kick
  a player (their client shows "an admin kicked you") or end the round now,
  scored as if the time limit had run out, so it counts for ratings. There
  are no bans: the game is meant for people who trust each other.

  Under the players, a form starts a new round at once on a map from
  `--maps` (default `maps/`) with the checked weapons. The form opens on
  the map and weapons in play, so changing only the map keeps the weapons,
  and leaving both restarts the round. A round in progress ends without being
  scored; press End round first if it should count. Players spawn with
  `--spawn-weapon` if it's still checked, or else the first checked weapon.
  The map list is read when the page loads, so a new `.map` file shows up
  on reload.
- **Leaderboard**, **Rounds** and the round and player pages read the database.
  They open their own read-only connections and never touch the game loop.

The admin asks for a password (HTTP Basic auth, any user name) taken from the
`LANSGIBBING_ADMIN_PASSWORD` environment variable. Unset, the server makes one
up at startup and prints it; set to an empty string, there's no login. The
justfile sets it empty, so `just server` and `just dev` have none. The admin
listens on loopback by default; binding it to a LAN address with no password
lets anyone on that network kick players, and the server prints a warning when
you do. Its POSTs require the `HX-Request` header, so a page on
another site can't send them through your browser.

The game loop stays synchronous. It publishes a status snapshot to the admin
three times a second and applies admin commands at the start of a tick. The
POST waits for that, so the page you see afterwards already reflects the kick.

## Hardening

- **Lag compensation.** Clients draw other players about 31 ms in the past.
  Each input carries the tick the client was drawing, and the server traces
  that input's shot against players rewound to it (up to 330 ms), so a shot
  hits if it was on target on the shooter's screen. The e2e tests shoot 0.2 m
  behind a strafing target's centre: every shot hits with lag compensation,
  and about 1 in 10 without it.
- **Rate limiting.** Each connection may send a burst of 128 packets, refilled
  at 128 a second (twice the input rate). Extra packets are dropped, and a
  client that keeps sending at 4x the input rate or more is disconnected.
- **No delta snapshots.** A full 16-player snapshot is 506 bytes. That's
  about 4.1 Mbit/s for the whole server at 64 Hz, nothing on a LAN, so
  snapshots stay full and simple.

## Toolchain note

`server/` builds with the latest stable Rust; run `rustup update stable`
before building. The release workflow installs the latest stable too, so
nothing pins an older compiler or holds crates back for one.
