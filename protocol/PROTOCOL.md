# lan-fps wire protocol

Version **1**. This file is the source of truth. `server/src/protocol.rs` and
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

## Encoding

Every message starts with a `u8` message ID. All integers and floats are
little-endian. `f32` is IEEE 754. A `str` is a `u8` byte length followed by that
many UTF-8 bytes. The server ignores client packets over 256 bytes and any
packet it can't decode.

## Shared constants

| Name | Value | Notes |
|---|---|---|
| `PROTOCOL_VERSION` | 1 | |
| `TICK_RATE` | 30 | Server sim and client input rate, in Hz |
| `MAX_PLAYERS` | 16 | Player IDs are 0..15 |
| `MAX_NAME_BYTES` | 16 | |
| `MOVE_SPEED` | 5.0 | m/s on the ground plane |
| `ARENA_HALF_SIZE` | 20.0 | Positions clamp to ±this on X and Z |
| `HELLO_TIMEOUT_MS` | 5000 | Server drops connections that don't say `Hello` in time |

## Coordinates

Godot conventions: Y up, -Z forward, metres. `yaw` is radians around +Y, 0
facing -Z. `pitch` is radians, positive looks up, clamped to ±1.55. A player's
position is the bottom of their capsule.

Movement in step 2: `wish = (move_x, move_y)` with X right and Y forward,
normalized if its length is over 1. With `forward = (-sin yaw, 0, -cos yaw)`
and `right = (cos yaw, 0, -sin yaw)`:

```
pos += (right * move_x + forward * move_y) * MOVE_SPEED / TICK_RATE
pos.x, pos.z = clamp(±ARENA_HALF_SIZE)
```

## Client → server

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x01 | `Hello` | 1 | `u16 version`, `str name` |
| 0x10 | `Input` | 0 | `u32 seq`, `f32 move_x`, `f32 move_y`, `f32 yaw`, `f32 pitch`, `u8 buttons` |

`Hello` must be the first message. The server answers with `Welcome` or
`Reject`.

The client sends one `Input` per client tick, with `seq` starting at 1 and
going up by 1 each time. The server queues them per player and applies one
per server tick, so every input is simulated once. It keeps at most 4 queued
and drops the oldest past that. On a tick with an empty queue it repeats the
last input. Inputs with `seq` at or below the last one queued are dropped.
`buttons` is reserved (bit 0 jump, bit 1 fire) and ignored in version 1.

## Server → client

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x02 | `Welcome` | 1 | `u8 player_id`, `u16 tick_rate`, `u32 server_tick` |
| 0x03 | `Reject` | 1 | `u8 reason` |
| 0x04 | `PlayerJoined` | 1 | `u8 player_id`, `str name` |
| 0x05 | `PlayerLeft` | 1 | `u8 player_id` |
| 0x20 | `Snapshot` | 0 | `u32 tick`, `u32 last_input_seq`, `u8 count`, then `count` × (`u8 player_id`, `f32 x`, `f32 y`, `f32 z`, `f32 yaw`, `f32 pitch`) |

`Reject` reasons: 1 version mismatch, 2 server full, 3 bad name, 4 protocol
error. The server disconnects the peer right after sending it.

After `Welcome`, the server sends `PlayerJoined` for every player already in
the game, including the new player, and broadcasts the new player's
`PlayerJoined` to the others. `PlayerLeft` goes to everyone when a player
disconnects.

The server sends a `Snapshot` to each joined client every tick.
`last_input_seq` is the newest `Input.seq` from that client that the server
has simulated, or 0 if none yet. Step 3's prediction uses it for
reconciliation.
