# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

LANsgibbing is a LAN-only multiplayer FPS: a Godot 4 client (`client/`) talks to an authoritative Rust server (`server/`) over ENet. There are no accounts, auth or anti-cheat by design; a player's name (ignoring ASCII case) is their identity.

## Commands

```
just server [args]          # cargo run the server; `just server --help` lists options
just client ADDR NAME       # Godot window that connects straight to a server
just dev [N] [server args]  # local playtest: server on 127.0.0.1:7777 (--lobby 4) + N client windows (default 1), bots fill the rest
just bots [args]            # lansgibbing-bot: AI bots that join a server on their own; `just bots --help`
just test                   # cargo test, then `just e2e`
just e2e                    # Godot bots and a headless client smoke test against throwaway servers on ports 7790-7799 (admin on 8796)
just export-map NAME        # client/maps_src/NAME.tscn -> maps/NAME.map
just demo [OUT]             # off-screen recording of client/demo/demo.gd on maps/demo.map (default dist/demo.mp4)
just record-map MAP [PLAYERS] [OUT] [server args]  # off-screen recording of a round of bots on maps/MAP.map from a circling spectator camera
just release 1.2.3          # dist/1.2.3/: Linux tar.gz + Windows zip (client, server, lansgibbing-bot, maps)
just export-templates       # once: verified Godot export templates for `just release`
```

Releases: the `VERSION` env var (set by `just release`) is baked into the server via `option_env!` in `server/src/lib.rs`; the client gets it by exporting from a temp copy of `client/` with `config/version` stamped into `project.godot`. Export presets live in `client/export_presets.cfg` (Linux, Windows; no web, since browsers can't do ENet/UDP). `godot_version` in the justfile must match the installed Godot exactly. Pushing a `v*` tag runs `.github/workflows/release.yml`, which does the same build on Ubuntu 22.04 and publishes a GitHub release.

Rust only, from `server/`:

```
cargo test                              # unit + integration
cargo test --lib sim                    # one module's unit tests
cargo test --test net admin             # integration tests matching "admin"
cargo test --lib -- rating persist      # several filters go after --
cargo clippy --all-targets              # kept warning-free
cargo test --release --lib bot::tests::ladder -- --ignored --nocapture   # skill-vs-skill table for tuning bots
```

"Bot" means two things. The Godot test bots (`client/tests/bot.gd`) are scripted e2e checks that join as people. The AI bots (`server/src/bot/`) play the game. A single Godot test bot (needs a running server): `godot --headless --path client --script res://tests/bot.gd -- --server 127.0.0.1:7777 --name ada`. Its options are documented at the top of `client/tests/bot.gd`. Bots print PASS/FAIL and exit 0/1.

## Toolchain constraints

The project tracks the latest stable Rust, locally (rustup `stable`) and in `release.yml` (`dtolnay/rust-toolchain@stable`). There's no `rust-version` in `Cargo.toml`, so clippy suggests the newest std APIs; take them. `cargo update` is safe.
- Arch's `rust` package can sit ahead of `~/.cargo/bin` on PATH. Its sysroot has no `x86_64-pc-windows-gnu` std, so Windows builds fail with "can't find crate for `core`" until rustup's directory comes first. `rustc --print sysroot` should be under `~/.rustup`.
- Windows builds also need mingw-w64. The `CFLAGS_x86_64_pc_windows_gnu=-D_WIN32_WINNT=0x0A00` in `just release` is what lets the bundled SQLite compile against Ubuntu 22.04's older mingw headers (`GetTickCount64` undeclared without it).

## Architecture

**The protocol is mirrored by hand in three places.** `protocol/PROTOCOL.md` is the source of truth (wire format, constants, movement, collision, rounds, lag compensation). `server/src/protocol.rs` and `client/net/protocol.gd` mirror it. Change all three together. `PROTOCOL_VERSION` stays 0 until the first release; after that, bump it on any wire change.

**Simulation is also mirrored for client prediction.** `server/src/sim.rs` (`step_player`, movement (`move_on_foot`, which AI bots also use) plus weapon swaps, cooldowns and firing) ↔ `client/net/movement.gd`, and `server/src/map.rs` (parse, `sweep_axis`, `walk_axis`, `snap_down`, `on_ground`, `raycast`, `fnv1a`) ↔ `client/net/map.gd`. Both use f32 and `COLLISION_EPS = 1e-4`. Prediction error is currently exactly 0 and the bots fail if it exceeds 1 mm, so any movement or collision change must land identically on both sides. The server skips players with no queued input entirely (not even gravity) so prediction stays exact.

**Vehicles are not mirrored.** `server/src/vehicle.rs` (the `Vehicle` trait; `Car`, `Tank` and `Plane`, each built on a shared `Rig` of suspension, tyres and map collision) runs only on the server; clients interpolate vehicles from snapshots and don't predict a player inside one. Only the shapes and guns (`VehicleStats` in protocol.rs ↔ `VEHICLES` in protocol.gd) and `vehicle::distance` ↔ `P.vehicle_distance` are shared. A tank's turret aim travels in snapshots (`VehicleState::aim`); the client sends a yaw and pitch from the turret to whatever the camera's centre is on (`main.gd` `_aim`), since the camera sits above and behind it. Prediction skips its error check for any input where either side had the player in a vehicle, so getting in and out (decided by the server, like pickups) doesn't count as a misprediction. Rockets aren't mirrored or in snapshots either: `RocketFired` carries the launch tick, origin and direction, and `client/game/rockets.gd` draws each one along that straight line until it reaches where `RocketExploded` put it.

**Server layers** (each owns the next, nothing else touches them):
- `server.rs`: ENet host and the fixed 64 Hz tick loop. Owns `Game`, connections, rate limits, and the links to the persist and admin threads. Single-threaded and synchronous. A spectator (`Conn::Spectating`, up to `MAX_SPECTATORS`) gets every broadcast and snapshot (`joined_peers`) but has no player ID, so it isn't in `joined()`, the `World` or persist; its presence alone starts `--lobby` bots.
- `game.rs` + `mode.rs`: rounds, intermission, scores; `GameMode` trait (only `Deathmatch` so far). A mode also carries the `WeaponRules` (weapons in play, spawn weapon) that `--weapons`/`--spawn-weapon` set. `Game::new_round` swaps in another map and weapons and starts a round at once, unscored.
- `sim.rs`: `World`: players, input queues, movement, hitscan with lag compensation (pose history of `MAX_REWIND_TICKS`, players and vehicles), rockets (flight, direct hits, splash; not lag compensated), explosive barrels (shot or caught in a blast, they blow up with a rocket's blast through the same `blast`/`apply_blast`), respawns, weapon spawners and pickups, health packs, and what all vehicles share: seats, interact (pick up / get in / get out), crash damage, roadkills, explosions, respawns and guns (`fire_vehicles`: the driver's fire button, credited to them, never hitting the vehicle that fired). `vehicle.rs` owns the per-kind physics behind `trait Vehicle`; a new kind is a new implementation plus a `VehicleKind` and its stats. Weapon stats live in `protocol.rs` (`Weapon::stats`) and `protocol.gd` (`WEAPONS`). Knows nothing about the network. Hitboxes (yaw-rotated body box + head sphere, `ray_hitboxes`) are separate from the axis-aligned movement collision box (`PLAYER_HALF_WIDTH`/`PLAYER_HEIGHT`, `CROUCH_DROP` shorter crouched; every collision query takes `crouched`, and rotated boxes adjust their standing region for it with `shrunk`). `crouched` is state, not just the button: crouching in the air raises the feet (the crouch jump), and standing up needs room. Crouching drops the head and the top of the body by `CROUCH_DROP`; sprinting leans everything above the hips (at `CROUCH_DROP`) forward by `SPRINT_LEAN`, so the pose history keeps both flags. `client/game/models.gd` `player()` draws the same shapes (`pose()` crouches and leans its `Upper` node), except that the bottom of the body box is two legs that swing as the player walks and the arms only show sprinting (client only, never hit separately).
- `persist.rs`: SQLite on its own thread. The tick loop sends `Job`s and polls `Reply`s, never blocking. Migrations are an append-only `MIGRATIONS` array tracked by `user_version`.
- `admin.rs`: axum + vendored htmx (`server/admin/htmx.min.js`) on its own thread and tokio runtime. The tick loop publishes a `Status` through a watch channel and applies `Command`s at the start of a tick, replying via oneshot after republishing status. Database pages open their own read-only connections (WAL). HTML is built with `format!` and the `esc`/`url_part` helpers; POSTs require the `HX-Request` header. The new-round form (its own page, `/round`, since the live view's refresh would undo the admin's choices) lists `--maps`; the admin thread loads and parses the chosen file, so `Action::NewRound` carries a ready `Map`, plus an optional `SpawnWeapon` that replaces the startup one from then on. The CSS keeps a dark and a light theme; any new colour needs at least 4.5:1 contrast in both.
- `rating.rs`: free-for-all Elo (start 1000, K = 32).

**AI bots** (`server/src/bot/`) are ENet clients, not part of the sim: they say Hello with the bot flag, get the same messages as the game, and send one input per snapshot. `server.rs` starts its own on threads (`bot::spawn`, one UDP socket each, recognised by that socket's address) to keep `--lobby` players while any person is in, drops them for people, and sends every bot (its own or `lansgibbing-bot`'s) a `BotSkill` on joining and each round. Bots are left out of `persist` (no Join, no rows in round records). `nav.rs` builds a grid of standing spots per map and finds edges (walks, jumps, crouch jumps) by running `sim::move_on_foot` between them, so it follows any movement or collision change; `NavCache` builds each map's once on its own thread. `brain.rs` turns messages into inputs; `Skill::new` holds every per-level number. `bot/tests.rs` plays bots against each other in a `Game` with no network, using `server::event_msg` to build the same messages.

**Client:** `net/net.gd` is the `Net` autoload (connection, decode, signals). `game/main.gd` is the coordinator: it keeps the shared state (players, vehicles, aim), sends input, drives `game/prediction.gd` (replays unacked inputs on each snapshot) and `game/interpolation.gd` (remote players 2 ticks behind; its `render_tick` is sent with each input for lag compensation), and handles the messages that touch several parts. Spectating (`Net.spectating`, `--spectate` or the menu's Spectate button) it sends no input and skips prediction; `game/spectator.gd` places the camera instead (a free camera through walls, or over a player's shoulder). Its header lists the parts: child nodes for the menu, HUD, camera rig, level, rockets and effects, plus static builders in `models.gd` and bindings in `controls.gd`. `game/settings.gd` holds what the player set in `user://settings.cfg` (connect screen name, colour and server; everything in the Escape menu, `game/escape_menu.gd`), writing only values that differ from their defaults. `set_value` emits `changed` and `main.gd` `_apply_settings` applies it. Key bindings are strings in that file (format at the top of `controls.gd`); `Controls.apply` rebuilds the InputMap from them, so actions only exist after main's `_ready`. Window mode and size are left alone when the command line places the window (`just dev`, `just demo`). A part connects to a `Net` signal itself only when it owns the whole reaction (the HUD takes `scoreboard`, rockets take `rocket_fired`), so `rg 'Net\.\w+\.connect' client/game` shows who handles what. `tests/smoke.tscn` runs the main scene headless in `just e2e`, fakes every drawn event through `Net`'s signals, drops and rejoins, and fails on any script error; it checks that nothing breaks, not how things look.

**Maps** are a text format (`lansgibbing-map 1`; see PROTOCOL.md) in `maps/`: axis-aligned or rotated boxes (each optionally with a colour, which only the client uses), spawns, weapon and vehicle spawners, health packs and barrels. Axis-aligned boxes keep their own fast collision path. Rotated boxes (`Obb` in map.rs) are convex regions of up to 15 face pairs, so they cost more per box, and only maps that use them pay for it. Every movement query and raycast tests only the boxes a 4 m X/Z grid (`Grid` in map.rs, `_build_grid` in map.gd) lists near it, in map order, so the answers are the same as testing every box (`grid_matches_testing_every_box` checks it on every map in `maps/`). A map's cost goes with how many boxes crowd one spot, not how many it has. The server sends the full text in `MapData` with an FNV-1a hash, and again to everyone when the admin switches maps; the client parses and builds geometry from it each time.

**Map scenes** live in `client/maps_src/`. `client/tools/map_export.gd` turns one into map text; `tools/export_map.gd` runs it from the command line (`just export-map`) and the editor plugin `client/addons/map_editor/` runs it when a map scene is saved. That plugin is the Map tab: `map_editor.gd` (toolbar, palette, property panel, adding/duplicating/deleting) and `map_view.gd` (its own camera on the editor's World3D, picking, the move/rotate/resize gizmo). Selection is `EditorSelection` and every change goes through the scene's undo history, so the Scene dock, inspector and 3D tab stay in step. A block's colour is a `StandardMaterial3D` on it (one per block, never shared); the map's palette is a `palette` metadata entry (`PackedColorArray`) on the scene root, used only by the editor. Changing a palette colour recolours every block that had it.

## Gotchas

- rusty_enet 0.4.1's `Packet::kind()` reports every received packet as reliable. Choose reliability by channel: 0 unreliable (Input, Snapshot), 1 reliable (everything else).
- The server disables ENet's packet throttle deceleration on connect; the default throttle drops unreliable inputs on RTT jitter, even on loopback.
- `client/game/main.gd` is indented with spaces; the other `.gd` files use tabs.
- In GDScript, don't use `:=` on the result of an untyped function (e.g. `_get_str`); Godot can't infer the type.
- Integration tests (`server/tests/net.rs`) start real servers on `127.0.0.1:0` and drive them with rusty_enet clients and a raw HTTP helper.
- The default server run creates `data/lansgibbing.db` (gitignored); use `--no-db` for throwaway runs.
- The server binary defaults to `--lobby 8`, so anything that runs it with Godot test bots as players (every e2e server, `just demo`) passes `--lobby 0`, or AI bots join and shoot them. `Server::bind` starts with no bots, so integration tests opt in with `set_bots`.
- Names ending in `(bot)` (ASCII case-insensitive) are for AI bots only; the server rejects a person's Hello with one, and a bot's without.
- Every Godot editor session on `client/`, headless or not, rewrites `project.godot`: it adds Godot's boilerplate header and drops the hand-written `; Must match TICK_RATE` comment. `--script` runs (bots, `just export-map`) don't. Check `git diff client/project.godot` before committing, and to try editor plugins, run the editor on a copy of `client/`.
- Nothing runs the Map tab automatically. In Godot 4.7, `EditorUndoRedoManager.version_changed` didn't fire on commits and `history_changed` didn't fire on Ctrl+Z, so the plugin listens to the scene history's own `UndoRedo.version_changed`, which fires on both. Its grid and floor are `RenderingServer` instances on render layer bit 22, which the 3D tab's cameras don't draw.
- The e2e driving bots need a small room, so `just e2e` writes its own `lane` map to a temp file rather than using `maps/garage.map`, the big vehicle field.
- `client/demo/record_map.gd` (`just record-map`) also extends `game/main.gd`, spectating, and uses `_camera`, `_hud` and `_names`.
- `client/demo/demo.gd` extends `game/main.gd` and uses its `_camera`, `_hud` (`kill_feed_only`), `_menu` (`address()`), `_prediction`, `_interp`, `_names`, `_latest_entities` and `_has_snapshot` directly, so renaming those can break `just demo`, which no test runs.
