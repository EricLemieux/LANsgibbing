# Performance fixes

A checklist from a profiling pass on 2026-12-01 (at commit c58485b). Each item says what's slow, how it was measured, what to change, and how to check the change. Line numbers were right at that commit and will drift.

## How it was measured

The server numbers came from a throwaway integration test that builds a `World` on a map, adds 16 players walking, turning, jumping and firing, and times `World::step` and snapshot encoding over 20 seconds of ticks. Its source is in the appendix. Run it in release and debug:

```
cd server
cargo test --release --test zz_perf_probe -- --ignored --nocapture
cargo test --test zz_perf_probe -- --ignored --nocapture
```

The client numbers came from a copy of `client/` (never the real one, since the editor rewrites `project.godot`) with an extra autoload that prints `Performance` monitors once a second, and `Time.get_ticks_usec()` timers around `main.gd` `_process`, `_physics_process` and `_on_snapshot`, `net.gd` `_process` and `decode_server`, and the replay loop in `prediction.gd` `reconcile`. It ran under `xvfb-run` with `--rendering-driver vulkan` at 1280x720 against a release server on `maps/vale.map` with `--lobby 16 --no-db --no-admin` (15 AI bots). See the `godot-screenshots-xvfb` memory for the Xvfb setup. Under Xvfb the fps sits around 20 because presenting to Xvfb's software framebuffer takes most of the frame, so compare script timers and draw calls, not fps. Godot's `TIME_PROCESS` monitor includes the draw and present, so it isn't a script timer either.

Baseline, server, per tick (the budget is 15.6 ms at 64 Hz):

| | shipment | garage | vale |
|---|---|---|---|
| `step`, release, 16 players | 29 µs | 113 µs | 222 µs |
| `step`, release, no players | 23 µs | 93 µs | 200 µs |
| `step`, debug, 16 players | | 1.76 ms | 4.4 ms |
| snapshots for 16 peers, release | 25 µs | 29 µs | 32 µs |
| snapshots for 16 peers, debug | | 0.5 ms | 0.6 ms |
| largest snapshot | 627 B | 803 B | 979 B |

Baseline, client, vale with 15 bots:

| What | Cost |
|---|---|
| GPU / renderer CPU | 2 to 7 ms / 2 to 4 ms a frame |
| Draw calls | about 1500 |
| Remote players in `main.gd` `_process` | 1.7 ms a frame |
| Vehicles in `_process` (`_update_vehicles`) | 1.0 ms a frame |
| HUD in `_process` | 0.9 ms a frame |
| `_on_snapshot` | about 60 ms a second |
| replaying inputs in `reconcile` | 46 ms a second, 8 inputs a call on average at 20 fps |
| `decode_server` | 21 to 29 ms a second, 230 to 330 µs a packet |
| `_physics_process` | 200 µs a tick |
| `interpolation.gd` `sample()` | 67 µs a call (micro-benchmark, 32 snapshots buffered) |

## Server

- [x] **Let parked vehicles sleep.** Done.
  - Result: the probe's vale step went from 207 µs to 12 µs a tick with no players and from 218 µs to 34 µs with 16. Garage went from 102 µs to 7.5 µs empty. The debug numbers are about the same as release now that the dev profile is optimised. `empty_vehicles_sleep_until_someone_gets_in` in `sim.rs` checks it.
  - What changed from the plan: `SLEEP_SPEED` is 0.01 (m/s and rad/s), not 1e-3, because parked planes never stop. They creep backwards at a steady 2.1 mm/s, so at 1e-3 two of vale's ten vehicles would never sleep. Every other kind settles under 1e-5. `SLEEP_TICKS` is half a second, not 8 ticks, because an empty car or plane eases its steering back to centre over up to 0.2 s, and stopping halfway would hand the next driver a turned wheel. A vehicle sleeps only with nobody inside, not just no driver, so a passenger getting in is still placed on it. Any occupant resets the count, so `get_in` didn't need touching.
  - Why: with nobody playing, vale still costs 200 µs a tick, about 20 µs for each of its 10 vehicles. A parked vehicle still runs `SUBSTEPS` (4) passes of suspension raycasts for every wheel (`Rig::wheels`) and contact tests for every surface point (`Rig::collide`) in `server/src/vehicle.rs`. It's also most of vale's debug tick (240 µs of 290 µs with the `opt-level = 1` dev profile).
  - Why it's safe: only a driver moves a vehicle. `apply_blast` (`sim.rs:823`) only damages vehicles and never pushes them, vehicles don't collide with each other, and the map never moves. Once a driverless vehicle has stopped, every later step gives the same answer.
  - Change: in `World::step_vehicles` (`sim.rs:610`), skip `car.model.step` while the vehicle has no driver and has been nearly still for a few ticks (speed and spin under something like 1e-3 for, say, 8 ticks, so a vehicle still settling after `respawn_vehicle` or a crash finishes first). Keep the count on `VehicleSlot` (`sim.rs:152`) and clear it whenever a driver gets in, on `respawn_vehicle`, `reset_vehicles` and `change_map`. `Body` already has `speed()`; spin is `body.spin`. Skipping the step returns an impact of 0, and `roadkills` needs speed, so skip that too.
  - Unaffected: clients only interpolate vehicles from snapshots, so prediction can't change.
  - Check: a unit test in `sim.rs` that a vehicle left alone stops stepping and that a driver getting in moves it again; `cargo test` (the vehicle tests) and `just e2e` (the driving bots on the `lane` map); the probe's "no players" row on vale should drop from about 200 µs to about 25 µs.

- [ ] **Encode each tick's snapshot once.**
  - Why: `Server::tick` (`server.rs:436-444`) clones the entity and vehicle lists and runs the full `ServerMsg::encode` for every joined peer, though only `last_input_seq` differs between them.
  - Change: encode once and patch bytes 5..9 (`last_input_seq`, after the 1-byte ID and the 4-byte tick) per peer, or add a small encoder that takes the shared body. Keep `ServerMsg::Snapshot`'s encode for tests and bots.
  - Gain: 30 µs to a few µs a tick in release, 65 µs to a few µs in debug. Small, but easy.
  - Check: `cargo test` (protocol round-trip tests), `just e2e`.

## Client

- [x] **Reconcile once per frame, not once per snapshot.** Done.
  - Result: on vale with 15 bots, capped at 15 fps under Xvfb, the replay went from 63 ms a second (64 calls, 8 inputs each) to 11 ms a second (15 calls, 7 inputs each). `main.gd` keeps the newest own entity and ack in `_own_entity`/`_own_ack` and reconciles at the top of `_process`, which runs after `Net`'s since `Net` is an autoload. The ack-polling idea below wasn't tried.
  - Found on the way, and fixed: the "pred error" line counted every respawn as a miss of 100 m or more. `World::step` respawns a player before running that tick's input, and the client predicted that input from where it died. `prediction.gd` now skips inputs where either side had the player dead, as it already did for vehicles, and the strafing victim in `just e2e` keeps predicting through its death and respawn to check it.
  - Why: `Net._process` (`net.gd:122`) handles every waiting packet in one frame. At low fps, two or three snapshots arrive between frames and `_on_snapshot` calls `_prediction.reconcile` for each, replaying every pending input each time (about 90 µs per `Movement.step` on vale) when only the last result counts. Slow frames mean more pending inputs, so this feeds on itself on slow machines. At 144 fps there's rarely more than one snapshot a frame and nothing changes.
  - Change: keep pushing every snapshot to `_interp` and keep the per-snapshot health and getting-in handling, but keep the newest own entity and ack and reconcile once, at the end of the frame's packets or at the start of the next `_physics_process`. The misprediction count in `reconcile` compares the acked input's predicted position, so check it still sees each ack it needs (acks it skips just aren't measured).
  - Related, riskier: polling `Net` at the start of `_physics_process` as well would make acks arrive sooner and shorten the pending list. That changes input timing, so only do it with the e2e bots watching prediction error (they fail above 1 mm).
  - Check: `just e2e` (prediction error must stay 0), and the "pred error" line in the in-game debug text.

- [x] **Merge the map's boxes into a few meshes.** Done.
  - Why: `level.gd` `build()` added one `MeshInstance3D` with its own `BoxMesh` per box and per rotated box (`Models.box`). Vale's 757 boxes gave about 1500 draw calls with the sun's shadow pass. The GTX 1650 copes (GPU 2 to 7 ms at 720p), but integrated graphics at a LAN party may not.
  - Change: `build()` now merges the boxes with `SurfaceTool` into one mesh per 32 m X/Z chunk (`CHUNK`, by box centre) for coloured boxes and one for checkered ones, so frustum culling still works chunk by chunk. Grouping by colour as first planned gave 339 meshes on vale, since its 34 colours are spread over every chunk, so colours go on the vertices instead (`vertex_color_is_srgb`, matching `albedo_color`). Vale has 48 box meshes; building them takes the same 30 ms as the old nodes did.
  - Result: 4 fixed camera poses on vale at 720p went from 1030 to 1450 draw calls to 320 to 430, and renderer CPU from 2.1 to 3.0 ms to 1.0 to 1.2 ms. Shipment and ramps lost 3 to 30 calls (about 125 to 95). Screenshots match to within 220 of 717k pixels (3% fuzz). The rest of vale's calls are its 10 vehicles (about 140 meshes), the weapon spawners' guns, health packs and barrels.
  - Vale boxes 55/64 and 418/427 (lines in `maps/vale.map`) overlapped with the same top height and different colours, so they z-fought. Both `Shoulder` boxes in `maps_src/vale.tscn` now stop where the grey `Ridge/West` box starts, so the grey wins and the union, and so collision, is unchanged. No other map has a pair like that.

- [ ] **Decode snapshots more cheaply.** Lower priority; real work.
  - Why: `decode_server` (`protocol.gd:434`) builds a string-keyed `Dictionary` per entity and vehicle, plus small arrays for weapons and cooldowns, for 230 to 330 µs a packet on average.
  - Change: typed inner classes for entities and vehicles, or reading only what the frame needs. Every consumer (`main.gd`, `interpolation.gd`, `prediction.gd`, `tests/bot.gd`, `tests/smoke.gd`, `demo/demo.gd`) reads these dictionaries, so it's a wide change. The interpolation fix took `main.gd` `_process` from 3.4 ms to 1.3 ms a frame on vale, so measure `decode_server` again against that before taking this on.

- [x] **Update the debug stats text a few times a second.** Done: `main.gd` `_show_stats`, every `STATS_INTERVAL` (0.25 s).
  - Why: `main.gd` `_process` formats four lines of stats and `hud.gd` `set_stats` sets the label every frame, so it's laid out again every frame. The label is always shown.
  - Change: refresh it 4 times a second; `net_stats.gd` already counts over one-second windows.

## Not worth doing yet

- **Quantised snapshots.** About 8 Mbit/s with 16 players is fine on a wired LAN, and your own entity has to stay exact f32 for prediction. Look again if Wi-Fi games drop snapshots.
- **Bot A\* allocations.** `Nav::path` (`server/src/bot/nav.rs:137`) allocates three vectors the size of the node list per search, but bots only search when their goal changes. Wait for a profile to show it.
- **LTO and `codegen-units = 1` for releases.** Probably a few percent. Unmeasured.

## Appendix: server probe

Save as `server/tests/zz_perf_probe.rs`, run as above, and delete it afterwards.

```rust
use std::sync::Arc;
use std::time::Instant;
use lansgibbing_server::map::Map;
use lansgibbing_server::protocol::*;
use lansgibbing_server::sim::{World, WeaponRules};

fn probe(path: &str, players: u8) {
    let map = Arc::new(Map::load(std::path::Path::new(path)).unwrap());
    let mut w = World::new(map, WeaponRules::default());
    for id in 0..players { w.add_player(id, format!("p{id}")); }
    let ticks = 64 * 20;
    let mut seq = 0;
    let (mut t_step, mut t_snap, mut bytes) = (0.0, 0.0, 0usize);
    for t in 0..ticks {
        seq += 1;
        for id in 0..players {
            let yaw = ((t / 64 + id as u32 * 7) % 13) as f32 * 0.5;
            let buttons = if t % 50 < 3 { BTN_FIRE } else { 0 } | if t % 97 == 0 { BTN_JUMP } else { 0 };
            w.push_input(id, Input { seq, move_x: 0.3, move_y: 1.0, yaw, pitch: 0.0, buttons,
                view_tick: w.tick.saturating_sub(2).max(1), view_frac: 0 });
        }
        let a = Instant::now();
        w.step();
        t_step += a.elapsed().as_secs_f64();
        w.drain_events();
        let a = Instant::now();
        let entities = w.snapshot();
        let vehicles = w.vehicle_states();
        for _ in 0..players {
            let m = ServerMsg::Snapshot { tick: w.tick, last_input_seq: seq, entities: entities.clone(),
                vehicles: vehicles.clone() };
            bytes = m.encode().len();
        }
        t_snap += a.elapsed().as_secs_f64();
    }
    println!("{path:22} {players:2}p  step {:7.1} us/tick   snapshots(all peers) {:6.1} us/tick   snapshot {bytes} B",
        t_step / ticks as f64 * 1e6, t_snap / ticks as f64 * 1e6);
}

#[test]
#[ignore]
fn perf_probe() {
    for m in ["../maps/shipment.map", "../maps/garage.map", "../maps/vale.map"] {
        probe(m, 0);
        probe(m, 16);
    }
}
```
