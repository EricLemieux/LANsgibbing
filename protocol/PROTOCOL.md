# lan-fps wire protocol

Version **9**. This file is the source of truth. `server/src/protocol.rs` and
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
| `PROTOCOL_VERSION` | 9 | |
| `TICK_RATE` | 30 | Server sim and client input rate, in Hz |
| `MAX_PLAYERS` | 16 | Player IDs are 0..15 |
| `MAX_NAME_BYTES` | 16 | |
| `MOVE_SPEED` | 5.0 | m/s on the ground plane |
| `GRAVITY` | 20.0 | m/s² |
| `JUMP_SPEED` | 7.0 | m/s, about 1.2 m high |
| `EYE_HEIGHT` | 1.6 | Shots start here above the player's position |
| `PLAYER_HALF_WIDTH` | 0.4 | Half the width of the movement collision box |
| `PLAYER_HEIGHT` | 1.8 | Collision box height, and the top of the head |
| `STEP_HEIGHT` | 0.3 | Players walk up steps and slopes this high per input, and down them without falling |
| `WALKABLE_NORMAL_Y` | 0.7 | A face is walkable if its outward normal's Y is at least this: up to about 45° |
| `BODY_HEIGHT` | 1.4 | Body hitbox: a box from the feet up to here |
| `BODY_HALF_WIDTH` | 0.3 | Body hitbox, half its width across the shoulders |
| `BODY_HALF_DEPTH` | 0.2 | Body hitbox, half its depth front to back |
| `HEAD_RADIUS` | 0.2 | Head hitbox: a sphere centred `PLAYER_HEIGHT - HEAD_RADIUS` (= `EYE_HEIGHT`) up |
| `MAX_HEALTH` | 100 | |
| `WEAPON_RANGE` | 100.0 | m, for every weapon |
| `PICKUP_RADIUS` | 1.5 | m from a player's position to a weapon they can pick up |
| `WEAPON_RESPAWN_TICKS` | 300 | Server ticks from a weapon being picked up to its spawner filling again (10 s) |
| `RESPAWN_TICKS` | 90 | Server ticks from death to respawn (3 s) |
| `MAX_REWIND_TICKS` | 10 | Lag compensation rewinds at most this far (~333 ms) |
| `HELLO_TIMEOUT_MS` | 5000 | Server drops connections that don't say `Hello` in time |

## Weapons

| ID | Name | Body | Head | Fires | `fire_interval` |
|---|---|---|---|---|---|
| 1 | `pistol` | 50 | 100 | once per press | 0 |
| 2 | `rifle` | 20 | 40 | while held | 15 (2 shots/s) |
| 3 | `sniper` | 100 | 200 | once per press | 60 (2 s) |

Body and Head are damage per hit. ID 0 on the wire means no weapon. A
weapon's `fire_interval` is how many simulated inputs it waits after firing
before it can fire again; 0 means the next press can fire.

Each player has two weapon slots and holds one of them. They spawn with the
game's spawn weapon (see Rounds) in the first slot, in hand, and the second
slot empty. Each slot has its own cooldown, and both count down on every
simulated input, so swapping to the other weapon and back doesn't skip a
wait. Swap moves to the other slot if it holds a weapon.

Pickup takes the nearest weapon lying within `PICKUP_RADIUS` that the player
isn't already holding. It goes into an empty slot if there is one, or
replaces the weapon in hand, and it's in hand afterwards with no cooldown.
A replaced weapon is gone. Dead players can't pick up.

Weapons lie at weapon spawners (see Maps). A spawner that's been emptied
fills again `WEAPON_RESPAWN_TICKS` later. A spawner that names a weapon
fills with it, or stays empty if the game doesn't use that weapon. One
without a name picks one of the game's weapons at random each time it
fills. Every spawner fills when the server starts and at the start of each
round.

## Coordinates

Godot conventions: Y up, -Z forward, metres. `yaw` is radians around +Y, 0
facing -Z. `pitch` is radians, positive looks up, clamped to ±1.55. A player's
position is the point between their feet.

## Maps

A map is UTF-8 text, one statement per line. `#` starts a comment; blank
lines are ignored. Numbers are decimal floats.

```
lan-fps-map 1                       first non-blank line, exactly
name arena                          1-32 of [A-Za-z0-9_-]
bounds MIN_X MIN_Z MAX_X MAX_Z      play area; the floor is y = 0
box MIN_X MIN_Y MIN_Z MAX_X MAX_Y MAX_Z [YAW PITCH ROLL]
                                    solid, up to 2048
spawn X Y Z YAW                     up to 64; at least one
weapon X Y Z [NAME]                 weapon spawner, up to 64; NAME is a
                                    weapon from the table in Weapons, or
                                    leave it out for a random one
```

A box runs from MIN to MAX. With three more numbers (radians) it's rotated
about its centre: its own X, Y and Z axes are the columns of
`Ry(yaw) · Rx(pitch) · Rz(roll)`, which is Godot's default rotation order.
Positive pitch raises the box's -Z end, so a tilted box makes a ramp. All
three zero is the same as leaving them out.

The server rejects maps over 64 KiB, boxes with min not below max, and
spawns or weapon spawners outside the bounds or where a player standing
there would overlap a box. It loads a map at
startup (`--map`), the admin can switch to another (see Rounds), and it
sends the map's text to each client in `MapData`, so clients never need
their own copy. `client/tools/export_map.gd` writes this
format from a Godot scene (`just export-map NAME`): `CSGBox3D` nodes, or
`MeshInstance3D` nodes with a `BoxMesh`, become boxes, and `Marker3D` nodes
named `Spawn*` become spawns that face along their Y rotation.
`WeaponSpawner` nodes (`client/tools/weapon_spawner.gd`) become weapon
spawners, for the weapon picked in their inspector or a random one. Rotated
nodes become rotated boxes, except that a box turned only by quarter turns
is written axis-aligned.

## Collision

Movement collides the player's collision box with map boxes. The collision
box is axis-aligned and doesn't turn: `pos ± PLAYER_HALF_WIDTH` on X and Z, and
`pos.y .. pos.y + PLAYER_HEIGHT` on Y. Players don't collide with each
other. `EPS = 1e-4`.

`sweep(axis, delta)` moves along one axis and stops at the nearest box in
the way. Sweeping one axis at a time can't tunnel through thin boxes.

- An axis-aligned box is in the way if the player overlaps it on the other
  two axes (each by more than `EPS`) and sits on the near side of it on this
  axis (within `EPS`). Stopping sets the position so the player's face lies
  exactly on the box's face.
- For a rotated box, think of the player as the point `pos` and the box as
  the region of positions where the player would overlap it. That region is
  convex, and bounded by a pair of parallel faces across each of up to 15
  unit axes `n`: the world X, Y and Z axes, the box's own three axes, and
  the cross product of each world axis with each box axis. Cross products
  shorter than `1e-6` are skipped, and so is an axis whose cross product with
  one already taken (world axes first) is shorter than `1e-6`. Across `n`
  the region holds the positions `p` with `mid - r < n·p < mid + r`, where
  `mid = n·centre - n.y · PLAYER_HEIGHT / 2` and
  `r = Σ half_i |n·axis_i| + PLAYER_HALF_WIDTH (|n.x| + |n.z|) + PLAYER_HEIGHT / 2 · |n.y|`.
  The box is in the way if the sweep's path, extended, enters the region
  shrunk by `EPS` on every face from outside it. Faces it runs parallel to
  (`|n·dir| < 1e-6`) must hold `pos` by more than `EPS`. The stop is where
  the path meets the region's surface, at most `EPS` back from where it
  starts. The face it meets there is the one entered last, and its outward
  normal is the contact normal.

A face is walkable if its outward normal's Y is at least
`WALKABLE_NORMAL_Y`, so box tops are, and rotated faces up to about 45°.
`on_ground` is true when `pos.y <= EPS`, when the player's bottom is within
`EPS` of an axis-aligned box's top and they overlap it on X and Z, or when a
downward sweep would stop on a rotated box within `EPS` with a walkable
contact normal.

`walk(axis, delta)` moves along X or Z. It sweeps, and if a box stopped the
sweep:

1. A resting player (see below) tries stepping up: `sweep(Y, STEP_HEIGHT)`
   from the start, then `sweep(axis, delta)`, then back down
   `sweep(Y, -(how far they went up))`, not below the floor. If that got
   farther along the axis than the plain sweep and ends `on_ground`, it's
   the result. This is how players climb slopes and stairs. Both sides skip
   the attempt when it can't succeed: the box in the way is axis-aligned, or
   rotated only about Y, and its top is more than `STEP_HEIGHT + EPS` above
   the player's feet.
2. Otherwise, if a rotated box stopped it with a contact normal `|n.y|`
   under `WALKABLE_NORMAL_Y`, the player slides along that face. Take the
   normal's level part `m` (normalized), and let `d` be the sweep direction
   with its part along `m` removed. The rest of the move times `|d|`
   continues along `d / |d|` from the stop, ending at the first box in the
   way (the same rules, along that direction). If `|d| < 1e-6` there's no
   slide.

`snap_down` keeps players on the ground walking down slopes and steps:
`sweep(Y, -STEP_HEIGHT)`, and if that reached the floor (clamp to y = 0) or
a box stopped it, and the player is then `on_ground`, that's where they
land.

## Per-input simulation

The server runs this once for each input it simulates. The client runs the
same steps to predict (`client/net/movement.gd`). `wish = (move_x, move_y)`
has X right and Y forward, normalized if its length is over 1.
`forward = (-sin yaw, 0, -cos yaw)` and `right = (cos yaw, 0, -sin yaw)`.
`dt = 1 / TICK_RATE`.

```
yaw, pitch = input (pitch clamped to ±MAX_PITCH)
cooldown[slot] = max(cooldown[slot] - 1, 0), for both slots
pressed = buttons held now that weren't on the previous simulated input
if dead: stop
resting = (vel_y == 0)
step = (right * move_x + forward * move_y) * MOVE_SPEED * dt
walk(X, step.x), then walk(Z, step.z)
clamp pos.x, pos.z so the collision box stays inside bounds
jumped = jump held and on_ground
if jumped: vel_y = JUMP_SPEED
vel_y -= GRAVITY * dt
sweep(Y, vel_y * dt); if a box stopped it: vel_y = 0
if pos.y <= 0: pos.y = 0, vel_y = 0
else if resting, not jumped, and no box stopped it:
    if snap_down lands: pos = there, vel_y = 0
if swap pressed and the other slot has a weapon: switch to it
weapon = the one in hand; if there's none: stop
if (automatic ? fire held : fire pressed) and cooldown[in hand] == 0:
    fire weapon, cooldown[in hand] = fire_interval
pickup = pickup pressed (the server resolves it after shots; see Server tick)
```

The previous input's buttons are remembered even while dead, so fire held
through a respawn isn't a press. `vel_y` is exactly 0 only after an input that ended with the player
standing on something or bumping a ceiling, or after spawning, so
`resting` needs no extra state.

## Server tick

1. Respawn players whose `RESPAWN_TICKS` are up, at full health with the
   spawn loadout, at the map spawn farthest from other living players,
   facing the spawn's yaw. Then fill weapon spawners whose
   `WEAPON_RESPAWN_TICKS` are up.
2. Each player with a queued input pops one and runs the per-input
   simulation. A player with no queued input isn't simulated at all that
   tick, so their state depends only on which inputs arrived. Prediction
   can then match it exactly.
3. Trace every shot fired this tick, then apply damage. Two players who
   fire on the same tick can kill each other. A shot is a ray from
   `pos + (0, EYE_HEIGHT, 0)` along
   `(-sin yaw cos pitch, sin pitch, -cos yaw cos pitch)`. It stops at the
   nearest hitbox of a living player other than the shooter, the nearest
   map box (rotated ones too), the floor (y = 0), or `WEAPON_RANGE`. The shooter's eye is where
   they are now, but other players are rewound to the input's view time
   (see Lag compensation). During intermission shots fire but do no damage.

   Each player has two hitboxes (see Hitboxes). A hit does the weapon's
   head or body damage (see Weapons).
4. Players who pressed pickup and are still alive pick up (see Weapons),
   lowest player ID first, so if two reach for one weapon the lower ID
   gets it.
5. Count kills and deaths, let the game mode score them, and check whether
   the round is over (see Rounds).
6. Send `ShotFired`, `Killed`, `Spawned` and `MatchState` events, one
   `Scoreboard` if any score changed, one `Pickups` if any weapon spawner
   changed, then a `Snapshot` to each client.

## Hitboxes

A player is a box body with a ball head, both relative to `pos`:

- Body: a box from y = 0 to `BODY_HEIGHT`, `2 × BODY_HALF_WIDTH` wide along
  the player's right (`(cos yaw, 0, -sin yaw)`) and `2 × BODY_HALF_DEPTH`
  deep along their forward (`(-sin yaw, 0, -cos yaw)`). It turns with yaw.
- Head: a sphere of `HEAD_RADIUS` centred at y = `PLAYER_HEIGHT - HEAD_RADIUS`,
  which is eye height, so a level shot at someone's eyes is a headshot.

A ray hits whichever it enters first. Clients draw players with the same
shapes, so what you see is what you can hit.

## Lag compensation

The client draws other players about 2 ticks in the past (see Client
prediction and interpolation), so it aims at where they were. Each `Input`
carries that time as `view_tick` plus `view_frac`/256: the interpolation
render tick when the input was made. `view_tick` 0 means "now", with no
rewind.

The server records every player's position, yaw and alive flag at the end of
each tick, for the last `MAX_REWIND_TICKS` ticks. Tracing a shot, it
clamps the view time to `[tick - MAX_REWIND_TICKS, tick]` and places each
other player there, interpolating linearly between the two recorded ticks
around it (yaw the short way round), the same way the client does. If the player was alive in one of
those ticks and dead in the other, or moved more than 3 m between them, it
uses the nearer tick instead. A player hit this way must be alive both at
the view time and now. Map boxes don't move and aren't rewound.

## Rounds

The server runs one game mode (`server/src/mode.rs`, `trait GameMode`). The
mode scores kills, decides when a round ends, and says which weapons are in
the game and which one players spawn with. The server sets them with
`--weapons` (default `pistol,rifle,sniper`) and `--spawn-weapon` (default
the first of `--weapons`, or `none`). There is one mode so far:

- `deathmatch`: each kill scores 1. The round ends when a player reaches
  the score limit (`--score-limit`, default 20, 0 for none), or at the time
  limit (`--time-limit`, default 600 s) with the leader winning, or a draw
  on a tie.

After a round comes an intermission (`--intermission`, default 10 s).
Players can move and shoot, but nothing does damage. Then scores reset to
zero, everyone respawns with the spawn loadout, every weapon spawner fills,
and the next round starts on the same map.

The web admin can also start a new round straight away, on any map in the
server's maps folder (`--maps`, default `maps`) and with any set of the
weapons (at least one). A round in progress ends there and isn't scored or saved.
Players spawn with `--spawn-weapon` if it's one of the new weapons, or else
the first of them in the order of the table in Weapons. The server sends
everyone `MapData`, even for the same map, and then on that tick `Spawned`
for every player, `MatchState`, `Scoreboard` and `Pickups`. Clients rebuild
the world from the new `MapData` as they do on joining.

## Client → server

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x01 | `Hello` | 1 | `u16 version`, `str name`, `u32 colour` |
| 0x10 | `Input` | 0 | `u32 seq`, `f32 move_x`, `f32 move_y`, `f32 yaw`, `f32 pitch`, `u8 buttons`, `u32 view_tick`, `u8 view_frac` |

`Hello` must be the first message. The server answers with `Welcome` or
`Reject`.

Colours are `0x00RRGGBB`. `Hello.colour` is the player's chosen model colour,
or `0xFFFFFFFF` for "no choice". The server saves a chosen colour for the
name. With no choice it starts the player on a default (a fixed palette
indexed by player ID), then switches to the saved colour, if there is one,
with `PlayerColour` once the database answers. The server reads a `Hello`
that ends after the name (as from clients before version 7) as "no
choice", so those clients get `Reject(VersionMismatch)`.

The client sends one `Input` per client tick, with `seq` starting at 1 and
going up by 1 each time. The server queues them per player and simulates one
per server tick, so every input is simulated once. It keeps at most 4 queued
and drops the oldest past that. Inputs with `seq` at or below the last one
queued are dropped. `buttons`: bit 0 jump, bit 1 fire, bit 2 pickup, bit 3
swap, all meaning "held this tick". A press is a bit that's set and wasn't
on the previous input the server simulated, so a tap shorter than a tick
must still be sent as one input with the bit set. `view_tick` and
`view_frac` are for lag compensation.

Each connection gets a packet allowance of 60 packets, refilled at 60 per
second (twice the input rate). The server drops packets past it. If it drops
more than 60 from one connection within a second, it sends
`Reject(ProtocolError)` and disconnects it. Normal play, including bursts
after a frame hitch, stays well inside the allowance.

## Server → client

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x02 | `Welcome` | 1 | `u8 player_id`, `u16 tick_rate`, `u32 server_tick` |
| 0x03 | `Reject` | 1 | `u8 reason` |
| 0x04 | `PlayerJoined` | 1 | `u8 player_id`, `str name`, `u32 colour` |
| 0x05 | `PlayerLeft` | 1 | `u8 player_id` |
| 0x06 | `ShotFired` | 1 | `u8 shooter`, `f32×3 origin`, `f32×3 end`, `u8 hit` (0xff = miss), `u8 headshot` (1 if `hit` was in the head), `u8 weapon` |
| 0x07 | `Killed` | 1 | `u8 killer`, `u8 victim` |
| 0x08 | `MapData` | 1 | `str map_name`, `str mode`, `u32 hash`, `u32 length`, then `length` bytes of map text |
| 0x09 | `Spawned` | 1 | `u8 player_id`, `f32×3 pos`, `f32 yaw` |
| 0x0A | `Scoreboard` | 1 | `u8 count`, then `count` × (`u8 player_id`, `i16 score`, `u16 kills`, `u16 deaths`, `u16 rating`) |
| 0x0B | `MatchState` | 1 | `u8 phase` (1 playing, 2 intermission), `u32 ends_at_tick`, `i16 score_limit`, `u8 winner` (0xff = none or draw) |
| 0x0C | `PlayerColour` | 1 | `u8 player_id`, `u32 colour` |
| 0x0D | `Pickups` | 1 | `u8 count`, then `count` × `u8 weapon` (0 = empty) |
| 0x20 | `Snapshot` | 0 | `u32 tick`, `u32 last_input_seq`, `u8 count`, then `count` × (`u8 player_id`, `f32×3 pos`, `f32 vel_y`, `f32 yaw`, `f32 pitch`, `u8 health`, `u8 flags`, `u8×2 weapons`, `u8×2 cooldowns`) |

Snapshot `flags`: bit 0 alive, bit 1 the second weapon slot is in hand.
`weapons` are the two slots' weapon IDs (0 = empty) and `cooldowns` each
slot's inputs left before it can fire.

`Pickups` lists what each of the map's weapon spawners holds, in the order
they appear in the map text. A client drops one whose count doesn't match
its own parse of the map.

`Reject` reasons: 1 version mismatch, 2 server full, 3 bad name, 4 protocol
error, 5 name taken (someone in the game has the same name, ignoring ASCII
case), 6 kicked by an admin, 7 banned. The server disconnects the peer right
after sending it. `Kicked`, `Banned` (an admin banned a connected player)
and `ProtocolError` (flooding) can also arrive after `Welcome`; the server
then sends `PlayerLeft` for that player to everyone else.

A ban matches a name, ignoring ASCII case, and optionally an IP address.
The server checks bans on `Hello`.

`Scoreboard.rating` is the player's rating for the current mode, rounded.
It's 0 while the server is still looking it up, or when the server runs
without a database. It changes at the end of each round.

After `Welcome`, the server sends `MapData`, `MatchState`, `Pickups`, then
`PlayerJoined` for every player already in the game, including the new
player. It broadcasts the new player's `PlayerJoined` to the others. On the
next tick everyone gets the new player's `Spawned` and a `Scoreboard`.
`PlayerLeft` goes to everyone when a player disconnects. `PlayerColour` goes
to everyone when a player's colour changes after `PlayerJoined`. `Pickups`
goes to everyone at the end of any tick in which a weapon was picked up or
a spawner filled.

`MapData.hash` is 32-bit FNV-1a over the map text with `\r` bytes removed.
The client checks it and its own parse of the text, and disconnects if
either fails. A large map spans several ENet fragments; the e2e tests send
a ~50 KB one. Clients ignore snapshots until `MapData` has arrived.
`MapData` comes again when the admin starts a round on another map. Snapshots
use the unreliable channel, so one from the new map can arrive just before
it.

`Spawned` goes to everyone when a player joins, respawns, or a round
starts. The client uses its own `Spawned` to face the spawn's yaw.

The server sends a `Snapshot` to each joined client every tick.
`last_input_seq` is the newest `Input.seq` from that client that the server
has simulated, or 0 if none yet.

## Client prediction and interpolation

The client applies each input to its own player as it sends it, and keeps
the inputs the server hasn't acked yet. On each snapshot it resets to the
server's `pos`, `vel_y`, weapons, slot in hand and cooldowns, drops inputs
up to `last_input_seq`, and replays the rest. It tells presses from holds
in the replay using the buttons of input `last_input_seq`, which is the
input the server last simulated. Swaps and shots are predicted this way;
pickups aren't, since they depend on other players, so a picked-up weapon
shows up with the snapshot that acks the press. Remote players render 2 ticks (~67 ms) behind the newest snapshot,
interpolated between the two snapshots around that time. A jump over 3 m
between snapshots is treated as a respawn and not interpolated.
