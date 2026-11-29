# lan-fps wire protocol

Version **2**. This file is the source of truth. `server/src/protocol.rs` and
`client/net/protocol.gd` mirror it by hand, so change all three together and
bump `PROTOCOL_VERSION` when the wire format changes.

## Transport

ENet over UDP, default port 7777. Clients open the connection with 2 channels.

| Channel | Flags | Used for |
|---|---|---|
| 0 | unreliable, sequenced | `Input`, `Snapshot` |
| 1 | reliable, ordered | everything else |

Pick reliability by channel. Don't read `Packet::kind()` on received packets:
rusty_enet 0.4.1 reports every one as reliable.

On connect the server sets the peer's packet throttle to interval 5000 ms,
acceleration 32, deceleration 0. ENet's default throttle drops unreliable
packets when round-trip time jitters, which loses inputs even on loopback.
ENet forwards the setting to the client, so both directions keep 100% of
unreliable packets.

## Encoding

Every message starts with a `u8` message ID. All integers and floats are
little-endian. `f32` is IEEE 754. A `str` is a `u8` byte length followed by that
many UTF-8 bytes. The server ignores client packets over 256 bytes and any
packet it can't decode.

## Shared constants

| Name | Value | Notes |
|---|---|---|
| `PROTOCOL_VERSION` | 2 | |
| `TICK_RATE` | 30 | Server sim and client input rate, in Hz |
| `MAX_PLAYERS` | 16 | Player IDs are 0..15 |
| `MAX_NAME_BYTES` | 16 | |
| `MOVE_SPEED` | 5.0 | m/s on the ground plane |
| `ARENA_HALF_SIZE` | 20.0 | Positions clamp to ±this on X and Z |
| `GRAVITY` | 20.0 | m/s² |
| `JUMP_SPEED` | 7.0 | m/s, about 1.2 m high |
| `EYE_HEIGHT` | 1.6 | Shots start here above the player's position |
| `CAPSULE_RADIUS` | 0.4 | Hitbox |
| `CAPSULE_HEIGHT` | 1.8 | Hitbox, including both caps |
| `MAX_HEALTH` | 100 | |
| `WEAPON_DAMAGE` | 25 | Per hit, so 4 hits kill |
| `WEAPON_RANGE` | 100.0 | m |
| `FIRE_INTERVAL_TICKS` | 8 | Simulated inputs between shots (~3.75 shots/s) |
| `RESPAWN_TICKS` | 90 | Server ticks from death to respawn (3 s) |
| `HELLO_TIMEOUT_MS` | 5000 | Server drops connections that don't say `Hello` in time |

## Coordinates

Godot conventions: Y up, -Z forward, metres. `yaw` is radians around +Y, 0
facing -Z. `pitch` is radians, positive looks up, clamped to ±1.55. A player's
position is the bottom of their capsule.

## Per-input simulation

The server runs this once for each input it simulates. The client runs the
same steps to predict (`client/net/movement.gd`). `wish = (move_x, move_y)`
has X right and Y forward, normalized if its length is over 1.
`forward = (-sin yaw, 0, -cos yaw)` and `right = (cos yaw, 0, -sin yaw)`.
`dt = 1 / TICK_RATE`.

```
yaw, pitch = input (pitch clamped to ±MAX_PITCH)
fire_cooldown = max(fire_cooldown - 1, 0)
if dead: stop
pos += (right * move_x + forward * move_y) * MOVE_SPEED * dt
pos.x, pos.z = clamp(±ARENA_HALF_SIZE)
if pos.y <= 0 and jump held: vel_y = JUMP_SPEED
vel_y -= GRAVITY * dt
pos.y += vel_y * dt
if pos.y <= 0: pos.y = 0, vel_y = 0
if fire held and fire_cooldown == 0: fire, fire_cooldown = FIRE_INTERVAL_TICKS
```

## Server tick

1. Respawn players whose `RESPAWN_TICKS` are up, at full health, at the
   point on a 12 m ring farthest from other living players.
2. Each player with a queued input pops one and runs the per-input
   simulation. A player with no queued input isn't simulated at all that
   tick, so their state depends only on which inputs arrived. Prediction
   can then match it exactly.
3. Trace every shot fired this tick, then apply damage. Two players who
   fire on the same tick can kill each other. A shot is a ray from
   `pos + (0, EYE_HEIGHT, 0)` along
   `(-sin yaw cos pitch, sin pitch, -cos yaw cos pitch)`. It stops at the
   nearest living capsule other than the shooter, at the floor (y = 0), or
   at `WEAPON_RANGE`. Targets are where they are after this tick's movement.
   There is no lag compensation yet.
4. Send `ShotFired` and `Killed` events, then a `Snapshot` to each client.

## Client → server

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x01 | `Hello` | 1 | `u16 version`, `str name` |
| 0x10 | `Input` | 0 | `u32 seq`, `f32 move_x`, `f32 move_y`, `f32 yaw`, `f32 pitch`, `u8 buttons` |

`Hello` must be the first message. The server answers with `Welcome` or
`Reject`.

The client sends one `Input` per client tick, with `seq` starting at 1 and
going up by 1 each time. The server queues them per player and simulates one
per server tick, so every input is simulated once. It keeps at most 4 queued
and drops the oldest past that. Inputs with `seq` at or below the last one
queued are dropped. `buttons`: bit 0 jump, bit 1 fire, both meaning "held
this tick".

## Server → client

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x02 | `Welcome` | 1 | `u8 player_id`, `u16 tick_rate`, `u32 server_tick` |
| 0x03 | `Reject` | 1 | `u8 reason` |
| 0x04 | `PlayerJoined` | 1 | `u8 player_id`, `str name` |
| 0x05 | `PlayerLeft` | 1 | `u8 player_id` |
| 0x06 | `ShotFired` | 1 | `u8 shooter`, `f32×3 origin`, `f32×3 end`, `u8 hit` (0xff = miss) |
| 0x07 | `Killed` | 1 | `u8 killer`, `u8 victim` |
| 0x20 | `Snapshot` | 0 | `u32 tick`, `u32 last_input_seq`, `u8 count`, then `count` × (`u8 player_id`, `f32×3 pos`, `f32 vel_y`, `f32 yaw`, `f32 pitch`, `u8 health`, `u8 flags`) |

Snapshot `flags`: bit 0 alive.

`Reject` reasons: 1 version mismatch, 2 server full, 3 bad name, 4 protocol
error. The server disconnects the peer right after sending it.

After `Welcome`, the server sends `PlayerJoined` for every player already in
the game, including the new player, and broadcasts the new player's
`PlayerJoined` to the others. `PlayerLeft` goes to everyone when a player
disconnects.

The server sends a `Snapshot` to each joined client every tick.
`last_input_seq` is the newest `Input.seq` from that client that the server
has simulated, or 0 if none yet.

## Client prediction and interpolation

The client applies each input to its own player as it sends it, and keeps
the inputs the server hasn't acked yet. On each snapshot it resets to the
server's `pos` and `vel_y`, drops inputs up to `last_input_seq`, and replays
the rest. Remote players render 2 ticks (~67 ms) behind the newest snapshot,
interpolated between the two snapshots around that time. A jump over 3 m
between snapshots is treated as a respawn and not interpolated.
