# Development

The Godot 4 client (`client/`) talks to an authoritative Rust server
(`server/`) over ENet. [PROTOCOL.md](../protocol/PROTOCOL.md) is the wire
format and the simulation rules both sides follow. `CLAUDE.md` at the root has
the architecture notes in depth.

## Setup

- Rust, latest stable. Run `rustup update stable` before building; nothing
  pins an older compiler or holds crates back for one.
- Godot 4, the version `godot_version` in the justfile names.
- [just](https://github.com/casey/just).
- For `just demo` and `just record-map`: `xvfb-run`, `ffmpeg` and a GPU with
  Vulkan. Without one Godot renders in software at about 24 fps.
- For `just export-models`: Blender.
- For `just sounds`: Python 3 with numpy and scipy, and ffmpeg with libvorbis.

## Commands

```
just server [args]          # cargo run the server; `just server --help` lists options
just client ADDR NAME       # Godot window that connects straight to a server
just spectate [ADDR] [NAME] # same, but spectating
just walk NAME              # walk maps/NAME.map alone, no server
just dev [N] [server args]  # server on 127.0.0.1:7777 (--lobby 4) + N client windows, bots fill the rest
just bots [args]            # AI bots that join a server on their own
just bot-ladder [ROUNDS]    # rate each bot skill by Elo; see docs/bots.md
just test                   # cargo test, then just e2e
just e2e                    # Godot bots and a headless client smoke test against throwaway servers
just export-map NAME        # client/maps_src/NAME.tscn -> maps/NAME.map
just export-models [NAME]   # client/models_src/NAME.blend -> client/models/NAME.glb
just sounds [NAME]          # synthesise client/sounds/NAME.ogg from client/tools/make_sounds.py
just demo [OUT]             # off-screen trailer of bots playing (default dist/demo.mp4)
just record-map MAP         # off-screen recording of a round of bots on one map; --pov films through their eyes
```

`just dev 4 --map maps/dust2.map` opens 4 clients; extra arguments go to the
server.

From `server/`:

```
cargo test                              # unit + integration
cargo test --lib sim                    # one module's unit tests
cargo test --test net admin             # integration tests matching "admin"
cargo clippy --all-targets              # kept warning-free
```

`server/` is formatted by hand at about 120 columns. Don't run `cargo fmt`.

## Layout

| Path | What's there |
|---|---|
| `protocol/PROTOCOL.md` | Wire format, shared constants, movement, collision and round rules |
| `server/` | Rust server: `sim` (world), `vehicle` (vehicle physics), `game` + `mode` (rounds), `map`, `server` (ENet + tick loop), `persist` + `rating` (SQLite), `admin` (web admin), `bot` (bots, and `lansgibbing-bot` to run them on their own) |
| `client/` | Godot project: `net/` (connection, codec, map, movement), `game/` (scene, prediction, interpolation), `tests/` (e2e bots and the smoke test), `demo/` (trailer and map recordings), `addons/map_editor/` (the editor's Map tab) |
| `client/maps_src/` | Map scenes for the editor. `blueprints/` holds pieces maps share |
| `client/models_src/` | Blender weapon models |
| `client/sounds/` | Sound effects, written by `client/tools/make_sounds.py` |
| `maps/` | Map files the server loads |
| `server/tests/maps/` | Small maps the tests are tuned to; not shipped |
| `docs/` | These docs |
| `spike/` | The original Godot-to-rusty_enet compatibility spike |

## Sounds

Every sound effect is synthesised by `client/tools/make_sounds.py` from a few
base effects: a burst of noise (an attack, a decay and a frequency band), a
thud (a low burst), a click, a plain tone and a train of pulses. Each sound is
two or three of them in sequence. A gunshot is a burst of full-band noise gone
in a few milliseconds, a darker burst a little longer and a thud, then the
action's click. Nothing rings: a pitched layer in an effect comes across as a
ding, so only the signals (countdown, flags, round, score) are tones.

`just sounds` writes them all to `client/sounds/` as Ogg Vorbis through
ffmpeg, or `just sounds pistol explosion` just those. Each sound seeds its own
random generator from its name and ffmpeg runs bit-exact, so a rebuild writes
the same bytes and git only shows the ones whose recipe changed. Commit the
script and the files.

Some sounds have several takes (`rifle_1.ogg` to `rifle_4.ogg`), and the
client picks one at random each time so automatic fire doesn't repeat itself.
Gunshots and explosions also have a far version (`rifle_far_1.ogg`), the boom
dulled, without the crack or the action, which the client plays instead when
the sound is more than 45 m away. Engines, tank tracks and wind are 2 s loops,
cross-faded end into start so they repeat without a seam.

The client reads the files at run time with
`AudioStreamOggVorbis.load_from_file`, like the gun models, so a fresh clone
needs no import step. Each one's `.ogg.import` says `importer="keep"`, and
the script writes it for a new file. `client/game/sounds.gd` plays them. Its
`SOUNDS` table gives each sound's volume, how far it carries and how much
its pitch varies, and needs a line for every sound. `ENGINES` lists each
vehicle's running sounds and how their pitch and volume follow its speed. A
new weapon needs a sound named after it, since a shot plays the sound with
its weapon's name.

## Tests

`just test` runs the Rust tests, then `just e2e`. The e2e run starts throwaway
servers on ports 7790 to 7799 and points scripted Godot bots at them. The bots
join as people, move, shoot, drive and check that client prediction matches
the server to within a millimetre. A headless smoke test runs the real main
scene, fakes every drawn event, and fails on any script error.

One Godot test bot against a running server:

```
godot --headless --path client --script res://tests/bot.gd -- --server 127.0.0.1:7777 --name ada
```

Its options are at the top of `client/tests/bot.gd`. It prints PASS or FAIL
and exits 0 or 1.

## The trailer

`just demo` records a trailer of under 30 seconds: AI bots playing rounds on
vale, shipment, dust2 and medina, filmed in an off-screen X server by
`client/demo/demo.gd`, which spectates each round. For every shot it lists it
waits for the moment (a bot firing the right gun, a tank firing, a plane in
the air), films it, and keeps it only if the moment came off, so each run cuts
a different trailer. A run takes a few minutes.
