# LANsgibbing wire protocol

Version **0**. This file is the source of truth. `server/src/protocol.rs` and
`client/net/protocol.gd` mirror it by hand, so change all three together.
`PROTOCOL_VERSION` stays 0 until the first release. After that, bump it when
the wire format changes.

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
| `PROTOCOL_VERSION` | 0 | |
| `TICK_RATE` | 64 | Server sim and client input rate, in Hz |
| `MAX_PLAYERS` | 32 | Player IDs are 0..31 |
| `MAX_SPECTATORS` | 4 | Spectators at once, on top of `MAX_PLAYERS` (see Spectators) |
| `MAX_NAME_BYTES` | 16 | |
| `MOVE_SPEED` | 6.0 | m/s on the ground plane |
| `SPRINT_SPEED` | 9.0 | m/s sprinting |
| `CROUCH_SPEED` | 3.0 | m/s crouched |
| `ZOOM_SPEED` | 3.5 | m/s zoomed (aiming down the sights) |
| `CROUCH_DROP` | 0.7 | Crouched, the eye, the head and the top of the body hitbox are this much lower |
| `SPRINT_LEAN` | 0.35 | Radians the head and upper body hitbox lean forward sprinting |
| `GRAVITY` | 20.0 | m/s² |
| `JUMP_SPEED` | 7.0 | m/s, about 1.2 m high |
| `SPRAY_SHOTS` | 8 | A burst's spray stops climbing after this many shots (see Weapons) |
| `EYE_HEIGHT` | 1.6 | Shots start here above the player's position (`CROUCH_DROP` lower crouched) |
| `PLAYER_HALF_WIDTH` | 0.4 | Half the width of the movement collision box |
| `PLAYER_HEIGHT` | 1.8 | Collision box height, and the top of the head |
| `STEP_HEIGHT` | 0.3 | Players walk up steps and slopes this high per input, and down them without falling |
| `WALKABLE_NORMAL_Y` | 0.7 | A face is walkable if its outward normal's Y is at least this: up to about 45° |
| `BODY_HEIGHT` | 1.4 | Body hitbox: a box from the feet up to here |
| `BODY_HALF_WIDTH` | 0.3 | Body hitbox, half its width across the shoulders |
| `BODY_HALF_DEPTH` | 0.2 | Body hitbox, half its depth front to back |
| `HEAD_RADIUS` | 0.2 | Head hitbox: a sphere centred `PLAYER_HEIGHT - HEAD_RADIUS` (= `EYE_HEIGHT`) up |
| `MAX_HEALTH` | 100 | |
| `PICKUP_RADIUS` | 1.5 | m from a player's position to a weapon they can pick up |
| `WEAPON_RESPAWN_TICKS` | 640 | Server ticks from a weapon being picked up to its spawner filling again (10 s) |
| `HEALTH_PACK_HALF_WIDTH` | 0.3 | Half the width of a health pack's box, on X and Z |
| `HEALTH_PACK_HEIGHT` | 0.8 | Height of a health pack's box |
| `HEALTH_RESPAWN_TICKS` | 1280 | Server ticks from a health pack being taken to it coming back (20 s) |
| `BARREL_RADIUS` | 0.3 | Radius of an explosive barrel's cylinder |
| `BARREL_HEIGHT` | 1.0 | Height of a barrel's cylinder |
| `BARREL_HEALTH` | 50 | Damage a barrel takes before it blows up |
| `BARREL_RESPAWN_TICKS` | 1920 | Server ticks from a barrel blowing up to it coming back (30 s) |
| `RESPAWN_TICKS` | 192 | Server ticks from death to respawn (3 s) |
| `COUNTDOWN_TICKS` | 640 | Server ticks a round counts down, everyone frozen, before the fighting starts (10 s) |
| `MAX_REWIND_TICKS` | 21 | Lag compensation rewinds at most this far (~330 ms) |
| `VEHICLE_REACH` | 1.5 | m from the middle of a player's collision box to the nearest point of a vehicle they can get into |
| `ROADKILL_SPEED` | 6.0 | m/s; a vehicle this fast kills anyone on foot it touches |
| `VEHICLE_RESPAWN_TICKS` | 960 | Server ticks from a vehicle blowing up to it being back at its spawner (15 s) |
| `VEHICLE_COLOUR` | `0x808080` | A vehicle's colour until someone drives it |
| `ROCKET_SPEED` | 25.0 | m/s a rocket launcher's rocket flies at (a tank's go twice as fast; see Vehicles) |
| `ROCKET_LIFETIME_TICKS` | 320 | Server ticks a rocket flies before blowing up on its own (5 s) |
| `SPLASH_RADIUS` | 3.5 | m; a rocket's blast hurts what's this close |
| `GRENADE_SPEED` | 34.0 | m/s a grenade leaves the thrower's eye at (see Grenades) |
| `GRENADE_FUSE_TICKS` | 160 | Server ticks from a throw to the grenade blowing up (2.5 s) |
| `GRENADE_RADIUS` | 5.0 | m; a grenade's blast hurts what's this close |
| `SPAWN_GRENADES` | 1 | Grenades a player spawns with, if the game uses grenades |
| `HELLO_TIMEOUT_MS` | 5000 | Server drops connections that don't say `Hello` in time |
| `BOT_SUFFIX` | `(bot)` | Every bot's name ends with this, and nobody else's may (see Bots) |
| `MAX_BOT_SKILL` | 10 | Bot skill runs from 0 to this |
| `FLAG_RADIUS` | 1.5 | m on X and Z within which a player touches a capture-the-flag flag (see Objectives) |
| `FLAG_RETURN_TICKS` | 1920 | Server ticks a dropped flag lies before going home by itself (30 s) |
| `POINT_RADIUS` | 5.0 | m on X and Z within which a player is on a conquest point |
| `POINT_HEIGHT` | 3.0 | m above a point a player can be and still be on it |
| `CAPTURE_TICKS` | 640 | Server ticks one player takes to capture a point (10 s) |
| `POINT_SCORE_TICKS` | 640 | Server ticks between a held point's scores (10 s) |

## Weapons

| ID | Name | Body | Head | Fires | `fire_interval` | Range | `clip` | `spare` | `reload` |
|---|---|---|---|---|---|---|---|---|---|
| 1 | `pistol` | 50 | 100 | once per press | 17 (3.76 shots/s) | 100 m | 12 | 48 | 96 (1.5 s) |
| 2 | `rifle` | 20 | 40 | while held | 7 (9.14 shots/s) | 150 m | 30 | 120 | 128 (2 s) |
| 3 | `sniper` | 100 | 200 | once per press | 128 (2 s) | 300 m | 5 | 20 | 192 (3 s) |
| 4 | `rocket` | 500 | 500 | while held | 96 (1.5 s) | unlimited | 1 | 4 | 96 (1.5 s) |
| 5 | `grenade` | 200 | 200 | thrown | 0 | - | 0 | 3 | 0 |
| 6 | `shotgun` | 15 | 30 | once per press | 32 (0.5 s) | 40 m | 6 | 24 | 128 (2 s) |

Body and Head are damage per hit. The grenade is different from the rest:
it never goes in a slot, its damage is its blast's at the heart, and its
`spare` is the most grenades a player carries (see Grenades). Range is how far a hitscan shot reaches. The rocket launcher fires rockets rather
than hitscan shots (see Rockets); its damage is what a direct hit does,
enough to destroy a car. ID 0 on the wire means no weapon. A
weapon's `fire_interval` is how many simulated inputs it waits after firing
before it can fire again; 0 means the next press can fire.

Each round the shotgun fires is 9 pellets at once, each a hitscan shot of
its own with the damage above, its own `ShotFired` and its own hit. Pellet
0 goes where the round aims. Pellet `i` from 1 to 8 goes off that aim by
`r × cos angle` radians of yaw and `r × sin angle` of pitch (before the
cap), where `angle = (i - 1) / 8 × 2π` and `r` is 0.06 for odd `i` and 0.03
for even `i`: a ring of four at 0.06 with four more between them at half
that. The pattern is the same zoomed or not and on every shot. Every other
weapon fires one pellet, pellet 0. All 9 pellets landing do 135, and 7
are enough to kill, so one round kills out to about 13 m.

Each slot has rounds in its clip, up to `clip`, and spare rounds, up to
`spare`. A shot takes one round from the clip, and a weapon with an empty
clip doesn't fire. A reload takes `reload` simulated inputs and then moves
as many spare rounds into the clip as fit. It starts when reload is
pressed, when the shot that empties the clip is fired, or when the trigger
is pulled on an empty clip (whenever the weapon could otherwise fire), in
each case only if the clip isn't full and there are spare rounds. Only the
weapon in hand reloads, and it can't fire until the reload is done.
Swapping, dying, getting into a vehicle and respawning stop a reload, and
the rounds stay where they were. Vehicle guns have no ammo.

The rifle's shots climb as fire is held: each shot of a burst goes 0.004
radians (0.23 degrees) higher than the last, for up to `SPRAY_SHOTS` shots,
so the view stays put while the shots walk up. The first shot goes where
the player aims. A player's `spray` counts the shots since fire was last
let go; letting go, sprinting, swapping, picking up a weapon, dying, getting
into a vehicle and respawning reset it. The other weapons have no spray.
Vehicle guns don't spray.

Fired from the hip (not zoomed), a shot also strays up to the weapon's
`hip_spread` radians from where it aims: pistol 0.025, rifle 0.035, sniper
0.1, rocket launcher 0.03, shotgun 0.02 (the whole pattern moves together). Zoomed, it doesn't stray. The stray comes from
the input's `seq`, so the client can draw its own shot where the server
fires it: `h = lowbias32(seq)` (`h ^= h >> 16; h *= 0x7feb352d; h ^= h >> 15;
h *= 0x846ca68b; h ^= h >> 16`, all u32 wrapping), `angle = (h & 0xffff) /
65536 × 2π`, `r = sqrt((h >> 16) / 65536) × hip_spread`, and the shot's yaw
goes up by `r × cos angle` and its pitch (before the cap) by `r × sin
angle`. Vehicle guns don't stray.

Each player has two weapon slots and holds one of them. They spawn with the
game's spawn weapon (see Rounds) in the first slot, in hand, and the second
slot empty. Each slot has its own cooldown, and both count down on every
simulated input, so swapping to the other weapon and back doesn't skip a
wait. Swap moves to the other slot if it holds a weapon.

Interact (see Vehicles) picks up the nearest weapon lying within
`PICKUP_RADIUS` that the player isn't already holding, other than grenades,
unless a vehicle is nearer. The weapon goes into an empty slot if there is one, or replaces
the weapon in hand, and it's in hand afterwards with no cooldown, a full
clip, full spare rounds and no reload. A replaced weapon is gone. Dead
players can't pick up. Players spawn with full clips and spare rounds.

A living player on foot within `PICKUP_RADIUS` of a spawner holding a
weapon they already have, with fewer than its `spare` spare rounds for it,
takes it as ammo without pressing anything: their spare rounds for it go
back to `spare`, and the spawner empties as if it had been picked up.
Grenades work the same way: a player with fewer than the grenade's `spare`
grenades takes a spawner's grenade, and has `spare` (3) of them after.

Weapons lie at weapon spawners (see Maps). A spawner that's been emptied
fills again `WEAPON_RESPAWN_TICKS` later. A spawner that names a weapon
fills with it, or stays empty if the game doesn't use that weapon. One
without a name picks one of the game's weapons at random each time it
fills, grenades included. Every spawner fills when the server starts and at the start of each
round.

## Grenades

Throw (input bit 8) throws a grenade. Players spawn with `SPAWN_GRENADES`
when the game uses grenades (they're in `--weapons`), and none otherwise,
and carry up to the grenade's `spare`. A throw needs a press, a grenade, and
not to be sprinting, whatever is in hand; it doesn't touch the weapon in
hand, its cooldown or a reload.

A grenade leaves the thrower's eye on the tick they throw, at
`aim × GRENADE_SPEED` (the aim as for a shot, without spray or hip spread).
It first moves on the next tick, and blows up `GRENADE_FUSE_TICKS` after
the throw, before moving that tick. Each tick its velocity's Y drops by
`GRAVITY / TICK_RATE`, and then it moves by `velocity / TICK_RATE`. On the
way it bounces off map boxes, the floor and the edge of the bounds, up to 4
times a tick. Where it meets a surface, with outward normal `n` and `v_n =
velocity · n` (negative), it stops there, moves 0.01 m out along `n`, and
splits its velocity into `v_n × n` and the rest, along the surface:

- if `-v_n` is over 1 m/s it bounces: 0.5 × along − 0.4 × `v_n × n`
- otherwise it rolls: 0.8 × along, and nothing into the surface

and goes on with what's left of the tick's move. Grenades pass through
players, vehicles and barrels.

Its blast works like a rocket's (see Rockets) with nothing hit directly:
`round(200 × (1 - d / GRENADE_RADIUS))` to every player on foot, vehicle
and barrel, the thrower included, so it kills a player at full health out
to 2.5 m. A kill is cause grenade, credited to the thrower, or to the victim
if the thrower has left. During intermission it does no damage.

Snapshots list every grenade on its way, and `GrenadeExploded` says where
one blew up. Throws aren't sent on their own: the thrower's grenade count
in snapshots, and the new grenade in the next snapshot, show them.

## Health packs

A health pack heals a player back to `MAX_HEALTH`. Its box runs
`HEALTH_PACK_HALF_WIDTH` either side of the pack's position on X and Z, and
`HEALTH_PACK_HEIGHT` up from it. A living player on foot with less than
`MAX_HEALTH` takes a pack when their collision box touches its box (overlaps
it or meets it face to face). There's no button to press. A player at full
health walks through one and leaves it, and so does anyone in a vehicle. A
pack that's been taken comes back `HEALTH_RESPAWN_TICKS` later. Every pack
is there when the server starts and at the start of each round.

Clients draw a pack as a red plus of two bars, as wide as its box and with
its top at the box's top, turning about the pack's vertical axis.

## Barrels

An explosive barrel is an upright cylinder `BARREL_RADIUS` round and
`BARREL_HEIGHT` tall, standing on its position. Players and vehicles pass
through barrels. Shots and rockets don't: a shot stops at a barrel and does
its weapon's body damage, and a rocket blows up on one (see Rockets).

A barrel starts with `BARREL_HEALTH`. One with no health left blows up at
its middle, `pos + (0, BARREL_HEIGHT / 2, 0)`, with a rocket's blast (see
Rockets), which hurts players on foot, vehicles and other barrels. A kill is
cause barrel, credited to whoever did the damage that finished the barrel,
or to the victim if nobody did or that player has left. A barrel finished
by another barrel's blast is credited to whoever set off that one, and blows
up on the next tick, so a row of barrels goes off one after another.

A barrel that's blown up comes back `BARREL_RESPAWN_TICKS` later, at full
health. Every barrel is there when the server starts and at the start of
each round. During intermission barrels take no damage.

Clients draw a barrel as a red cylinder of its size.

## Coordinates

Godot conventions: Y up, -Z forward, metres. `yaw` is radians around +Y, 0
facing -Z. `pitch` is radians, positive looks up, clamped to ±1.55. A player's
position is the point between their feet.

## Maps

A map is UTF-8 text, one statement per line. `#` starts a comment; blank
lines are ignored. Numbers are decimal floats.

```
lansgibbing-map 1                       first non-blank line, exactly
name arena                          1-32 of [A-Za-z0-9_-]
bounds MIN_X MIN_Z MAX_X MAX_Z      play area; the floor is y = 0
box MIN_X MIN_Y MIN_Z MAX_X MAX_Y MAX_Z [YAW PITCH ROLL] [colour RRGGBB]
                                    solid, up to 2048
hull X Y Z X Y Z ... | I I I ... | I I I ... [colour RRGGBB]
                                    convex solid, up to 512
decor box ... | decor hull ...      decoration: a box or hull that is
                                    drawn but not solid
spawn X Y Z YAW [TEAM]              up to 64; at least one. TEAM is a
                                    team from the table in Rounds, or
                                    leave it out for any team, or `ffa`
                                    for modes without teams only; a map
                                    with `ffa` spawns spawns those
                                    players only there
weapon X Y Z [NAME]                 weapon spawner, up to 64; NAME is a
                                    weapon from the table in Weapons
                                    (grenade too), or leave it out for a
                                    random one
vehicle X Y Z YAW [KIND]            vehicle spawner, up to 16; X Y Z is the
                                    ground under the vehicle's centre and
                                    KIND a vehicle from the table in
                                    Vehicles, `car` if left out
health X Y Z                        health pack, up to 64; X Y Z is the
                                    middle of the bottom of its box
barrel X Y Z                        explosive barrel, up to 64; X Y Z is
                                    the middle of its bottom
flag X Y Z TEAM                     capture-the-flag base, at most one per
                                    team; X Y Z is the floor under the flag
point X Y Z                         conquest point, up to 8; X Y Z is the
                                    floor in its middle
sky day|night                       at most once; day if left out
light X Y Z RANGE [colour RRGGBB]   a lamp, up to 128; RANGE is in metres,
                                    above 0 and at most 50
```

A box runs from MIN to MAX. With three more numbers (radians) it's rotated
about its centre: its own X, Y and Z axes are the columns of
`Ry(yaw) · Rx(pitch) · Rz(roll)`, which is Godot's default rotation order.
Positive pitch raises the box's -Z end, so a tilted box makes a ramp. All
three zero is the same as leaving them out. `colour` and six hex digits
give the box its colour (sRGB); clients draw a box without one in their
default. The colour doesn't change how anything collides.

A hull is a convex solid with flat faces. Its vertices come first, in world
space, then `|` and one face per group: indices into the vertex list
(counting from 0), counter-clockwise seen from outside. It has 4 to 64
vertices and 4 to 32 faces, each face at least 3 indices, and at most 128
collision axes (see Collision). A face's outward unit normal is
`cross(b - a, c - a)` normalized (multiplied by `1 / length`), where `a`, `b`
and `c` are its first three vertices, and its plane is `n·p = n·a`. Both the
server and clients reject a hull when an index is out of range or repeats in
a face, a face's first three vertices give a cross product shorter than
`1e-6`, a face's other vertices are more than `1e-3` m off its plane, any
vertex is more than `1e-3` m outside any face's plane (it isn't convex, or a
face is wound the wrong way), a vertex isn't in any face, two faces' normals point the same way (their
cross product is shorter than `1e-6` and their dot product positive; they
should be one face), or an edge doesn't appear exactly once in each direction
(the faces don't close). `colour` works as it does for boxes.

`decor` in front of a `box` or `hull` statement makes it decoration. The
server checks it like any other box or hull, and it counts toward their
limits, but then drops it: nothing collides with decoration, so players,
shots, rockets, vehicles and AI bots' navigation go through it, and the
spawn and spawner checks below ignore it. Clients draw it like a solid but
leave it out of collision too, so prediction stays exact.

`sky` and `light` only change how clients draw the map. The server checks
them (`sky` takes `day` or `night`, once; a light takes four numbers, a range
within its limits and an optional colour) and drops them. A night map gets a
dark sky, a dim moon and a little blue ambient light, so its lights carry it.
A light shines its colour, warm white if it has none, out to RANGE with no
shadows, and clients draw a small glowing bulb where it is.

`flag` and `point` are objectives (see Objectives). Every mode but the one
that uses them ignores them, and clients draw them only in that mode.

The server rejects maps over 256 KiB, boxes with min not below max, spawns,
weapon spawners, health packs, flags or points outside the bounds or where a player
standing there would overlap a box, barrels outside the bounds or below the
floor, and vehicle spawners below the floor or where the
corners or centre of one of the vehicle's boxes, at rest there, would be
outside the bounds or inside a box. It loads a map at
startup (`--map`), the admin can switch to another (see Rounds), and it
sends the map's text to each client in `MapData`, so clients never need
their own copy. `client/tools/map_export.gd` writes this
format from a Godot scene (`just export-map NAME`, or saving the scene in
the editor's Map tab): `CSGBox3D` nodes, or
`MeshInstance3D` nodes with a `BoxMesh`, become boxes, and `SpawnPoint` nodes
(`client/tools/spawn_point.gd`) and other `Marker3D` nodes named `Spawn*`
become spawns that face along their Y rotation, for the team picked in a
`SpawnPoint`'s inspector or any team. A box or hull is written as `decor`
when it or a node above it has `decor` metadata set to true (the Map tab's
Decoration checkbox), and the bounds come from the other boxes and hulls.
`WeaponSpawner` nodes (`client/tools/weapon_spawner.gd`) become weapon
spawners, for the weapon picked in their inspector or a random one, and
`VehicleSpawner` nodes (`client/tools/vehicle_spawner.gd`) become vehicle
spawners facing along their Y rotation, `HealthPack` nodes
(`client/tools/health_pack.gd`) become health packs, and `Barrel` nodes
(`client/tools/barrel.gd`) become barrels, `FlagBase` nodes
(`client/tools/flag_base.gd`) become flags for the team picked in their
inspector, and `ControlPoint` nodes (`client/tools/control_point.gd`) become
points. `OmniLight3D` nodes become lights
with their range and colour, and a `sky` metadata entry of `night` on the
scene root writes `sky night`. Rotated nodes become rotated boxes,
except that a box turned only by quarter turns is written axis-aligned. A
box with a `StandardMaterial3D` gets its albedo colour. Any other mesh in a
`MeshInstance3D` (a `PrismMesh` wedge, a `CylinderMesh` pillar, an
`ArrayMesh` rock) becomes a hull: the exporter welds its triangles' corners
within 1 mm, merges triangles in one plane into a face, and fails with the
node's name if the mesh isn't convex or is over the limits. Hull vertices are
written to 0.1 mm.

## Collision

Movement collides the player's collision box with map boxes. The collision
box is axis-aligned and doesn't turn: `pos ± PLAYER_HALF_WIDTH` on X and Z, and
`pos.y .. pos.y + h` on Y, where `h` is `PLAYER_HEIGHT` standing and
`PLAYER_HEIGHT - CROUCH_DROP` crouched. Players don't collide with each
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
  That's the region for a standing player. For a crouched one each pair
  `(lo, hi)` becomes `(lo + CROUCH_DROP · max(n.y, 0), hi - CROUCH_DROP · max(-n.y, 0))`,
  computed that way on both sides (for a standing player it adds exactly 0).
  The box is in the way if the sweep's path, extended, enters the region
  shrunk by `EPS` on every face from outside it. Faces it runs parallel to
  (`|n·dir| < 1e-6`) must hold `pos` by more than `EPS`. The stop is where
  the path meets the region's surface, at most `EPS` back from where it
  starts. The face it meets there is the one entered last, and its outward
  normal is the contact normal.
- A hull works the same way, with its own axes and faces. Its axes, in this
  order: the world X, Y and Z axes, the face normals in map order, then
  `cross(w, e)` for each world axis `w` (X, Y, Z) and each edge direction
  `e`, normalized like face normals. Edge directions are `b - a` normalized
  for each pair of consecutive vertices `a`, `b` of each face (the last back
  to the first), in face order, skipping one parallel to a direction already
  taken. An axis is skipped by the same two rules as for rotated boxes.
  Across `n`, the region is `lo < n·p < hi` with
  `lo = min_v(n·v) - (ext + n.y · PLAYER_HEIGHT / 2)`,
  `hi = max_v(n·v) + (ext - n.y · PLAYER_HEIGHT / 2)` and
  `ext = PLAYER_HALF_WIDTH (|n.x| + |n.z|) + PLAYER_HEIGHT / 2 · |n.y|`,
  over the hull's vertices `v`. Crouching moves each pair as for rotated
  boxes.

A face is walkable if its outward normal's Y is at least
`WALKABLE_NORMAL_Y`, so box tops are, and rotated faces up to about 45°.
`on_ground` is true when `pos.y <= EPS`, when the player's bottom is within
`EPS` of an axis-aligned box's top and they overlap it on X and Z, or when a
downward sweep would stop on a rotated box or hull within `EPS` with a
walkable contact normal.

`walk(axis, delta)` moves along X or Z. It sweeps, and if a box stopped the
sweep:

1. A resting player (see below) tries stepping up: `sweep(Y, STEP_HEIGHT)`
   from the start, then `sweep(axis, delta)`, then back down
   `sweep(Y, -(how far they went up))`, not below the floor. If that got
   farther along the axis than the plain sweep and ends `on_ground`, it's
   the result. This is how players climb slopes and stairs. Both sides skip
   the attempt when it can't succeed: the box in the way is axis-aligned,
   rotated only about Y, or a hull whose every face normal has `n.y == 0` or
   `n.x == n.z == 0` exactly, and its top is more than `STEP_HEIGHT + EPS`
   above the player's feet.
2. Otherwise, if a rotated box or hull stopped it with a contact normal `|n.y|`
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

`fits(pos)` is true when `pos.y >= 0`, `pos` is inside the bounds as
clamped, and the player overlaps no axis-aligned box (on all three axes, by
more than `EPS`) and no rotated box or hull (`pos` inside the region by more
than `EPS` on every face).

Every one of these uses the collision box the player has: `crouched`
decides `h`.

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
if dead: crouched = sprinting = zoomed = false, spray = reload = 0; stop
if in a vehicle: crouched = sprinting = zoomed = false, spray = reload = 0
    interact = interact pressed; stop (see Vehicles)
resting = (vel_y == 0)
if crouch held and not crouched:
    crouched = true
    if not resting: pos.y += CROUCH_DROP   (in the air the feet come up)
else if crouch not held and crouched:
    try, in order, (pos.y - CROUCH_DROP) if not resting, then pos:
        the first standing player fits at: pos = there, crouched = false
    (no room: still crouched)
zoomed = zoom held
sprinting = sprint held and not zoomed and not crouched and move_y > 0
speed = SPRINT_SPEED if sprinting, CROUCH_SPEED if crouched and resting,
        ZOOM_SPEED if zoomed, else MOVE_SPEED
step = (right * move_x + forward * move_y) * speed * dt
walk(X, step.x), then walk(Z, step.z)
clamp pos.x, pos.z so the collision box stays inside bounds
jumped = jump held and on_ground
if jumped: vel_y = JUMP_SPEED
vel_y -= GRAVITY * dt
sweep(Y, vel_y * dt); if a box stopped it: vel_y = 0
if pos.y <= 0: pos.y = 0, vel_y = 0
else if resting, not jumped, and no box stopped it:
    if snap_down lands: pos = there, vel_y = 0
if swap pressed and the other slot has a weapon:
    switch to it, spray = 0, reload = 0
if fire not held or sprinting: spray = 0
(the throw below happens even when this stops early)
weapon = the one in hand; if there's none: stop
if reload > 0:
    reload -= 1
    if reload == 0: move min(clip size - clip, spare) rounds from spare to clip
reloadable = reload == 0 and clip < clip size and spare > 0
if reload pressed and reloadable: reload = weapon reload
if (automatic ? fire held : fire pressed) and cooldown[in hand] == 0
        and reload == 0 and not sprinting:
    if clip == 0:
        if reloadable: reload = weapon reload
    else:
        fire weapon's pellets at pitch + min(spray, SPRAY_SHOTS) * weapon spray
            (capped at straight up), plus the hip spread if not zoomed,
            clip -= 1, cooldown[in hand] = fire_interval
        spray += 1
        if clip == 0 and spare > 0: reload = weapon reload
if throw pressed and grenades > 0 and not sprinting:
    grenades -= 1, throw a grenade (see Grenades)
interact = interact pressed (the server resolves it last; see Server tick)
```

The previous input's buttons are remembered even while dead, so fire held
through a respawn isn't a press. `crouched` carries over from input to
input, since a crouched player can't always stand up; `sprinting` and
`zoomed` are as the last input left them. Zooming is aiming down the
sights: it stops a sprint, slows the player and takes away the hip spread.

Crouching shortens the collision box from the top on the ground, and from
the bottom in the air, keeping the head where it was. That's the crouch
jump: a jump's feet peak about 1.2 m up, and crouching on the way up takes
them `CROUCH_DROP` higher, onto ledges up to about 1.9 m. A crouched player
fits under anything `PLAYER_HEIGHT - CROUCH_DROP` (1.1 m) high, and stays
crouched, at `CROUCH_SPEED`, until there's room to stand. Sprinting
holds fire (clients put the gun away), and the gun is back on the first
input that isn't sprinting. `vel_y` is exactly 0 only after an input that ended with the player
standing on something or bumping a ceiling, after spawning, or after
getting out of a vehicle, so `resting` needs no extra state.

## Server tick

1. Respawn players whose `RESPAWN_TICKS` are up, at full health with the
   spawn loadout, at the map spawn farthest from other living players,
   facing the spawn's yaw. Then fill weapon spawners whose
   `WEAPON_RESPAWN_TICKS` are up, put back health packs whose
   `HEALTH_RESPAWN_TICKS` are up, barrels whose `BARREL_RESPAWN_TICKS` are
   up, and vehicles whose `VEHICLE_RESPAWN_TICKS` are up.
2. Each player with a queued input pops one and runs the per-input
   simulation. A player with no queued input isn't simulated at all that
   tick, so their state depends only on which inputs arrived. Prediction
   can then match it exactly. A driver's input also sets their vehicle's
   controls.
3. Step every vehicle, move everyone inside to its centre, and apply crash
   damage and roadkills (see Vehicles). Then each vehicle with a gun whose
   driver holds fire fires it, if it's ready (see Vehicles).
4. Trace every shot fired this tick, then apply damage. Two players who
   fire on the same tick can kill each other. A shot is a ray from
   the eye, `pos + (0, EYE_HEIGHT, 0)` (`CROUCH_DROP` lower if crouched), along
   `(-sin yaw cos pitch, sin pitch, -cos yaw cos pitch)`, or from a vehicle
   gun's muzzle along the way it points. It stops at the
   nearest hitbox of a living player on foot other than the shooter, the
   nearest vehicle's box other than the one it was fired from, the nearest
   barrel, the nearest map box (rotated ones and hulls too), the floor (y = 0), or
   the weapon's range. Where
   it starts is where the shooter is now, but other players and vehicles
   are rewound to the shooter's view time: their input's, or for a vehicle's
   gun the driver's last (see Lag compensation). During intermission shots
   fire but do no damage.

   Each player has two hitboxes (see Hitboxes). A hit does the weapon's
   head or body damage (see Weapons). A vehicle or barrel takes the
   weapon's body damage.
5. Move every rocket in flight, in the order they were fired, blowing up
   those that hit something (see Rockets). Then launch the rockets fired
   this tick, which first move on the next tick. Then grenades, in the
   order they were thrown: those whose fuse is up blow up and the rest
   move (see Grenades), and then the ones thrown this tick join them.
6. Barrels with no health left blow up (see Barrels), in map order, then
   vehicles with no health left (see Vehicles).
7. Hurt players take the health packs they touch (see Health packs),
   lowest player ID first, so if two touch one pack the lower ID gets it.
   Every player is checked, whether or not they had an input to simulate,
   and this comes after damage, so a shot that hurts someone standing on a
   pack is healed on the same tick. Then players on foot take the weapons
   they already hold as ammo (see Weapons), lowest player ID first and in the
   same way. Then players who pressed interact and
   are still alive interact (see Vehicles), lowest player ID first, so if
   two reach for one weapon the lower ID gets it, and if two get into an
   empty vehicle the lower ID drives.
8. Count kills and deaths, let the game mode score them, and check whether
   the round is over (see Rounds).
9. Send `ShotFired`, `RocketFired`, `RocketExploded`, `GrenadeExploded`, `BarrelExploded`,
   `VehicleDestroyed`, `Killed`, `Spawned` and `MatchState` events, one
   `Scoreboard` if any score changed, one `Pickups` if any weapon spawner,
   health pack or barrel changed, then a `Snapshot` to each client.

## Hitboxes

A player is a box body with a ball head, both relative to `pos`:

- Body: a box from y = 0 to `BODY_HEIGHT`, `2 × BODY_HALF_WIDTH` wide along
  the player's right (`(cos yaw, 0, -sin yaw)`) and `2 × BODY_HALF_DEPTH`
  deep along their forward (`(-sin yaw, 0, -cos yaw)`). It turns with yaw.
- Head: a sphere of `HEAD_RADIUS` centred at y = `PLAYER_HEIGHT - HEAD_RADIUS`,
  which is eye height, so a level shot at someone's eyes is a headshot.

Crouched, the top of the body box and the head are `CROUCH_DROP` lower: the
body runs from y = 0 to `BODY_HEIGHT - CROUCH_DROP`, and the head (still at
eye height) sits on it. Clients draw that as the player without legs.

Sprinting, the hips are at y = `CROUCH_DROP`, and the body splits there. The
part below stays put. The part above, from the hips to `BODY_HEIGHT`, and
the head lean forward `SPRINT_LEAN` about the line through the hips along
the player's right: a point `u` above the hips moves to `u × cos` up and
`u × sin` forward. The head's centre ends up
`(EYE_HEIGHT - CROUCH_DROP) × sin SPRINT_LEAN` (about 0.31 m) ahead of
where it would be standing. Nobody fires while sprinting, so the eye
doesn't move.

A ray hits whichever it enters first. Clients draw players with the same
shapes, so what you see is what you can hit.

## Rockets

A rocket leaves the shooter's eye on the tick they fire, along their aim
`dir` (as for a shot), or a tank's muzzle along its barrel (see Vehicles),
and flies straight at its `speed` (`ROCKET_SPEED` from the launcher, the
gun's speed from a tank) with no gravity. On tick `t` it's at
`origin + dir × speed × (t - fired) / TICK_RATE`. Each tick after
the one it was fired on, it moves on from where it was, and it blows up at
the first thing on the way:

- the hitbox of a living player on foot, other than whoever fired it
- a vehicle's box, other than the vehicle it was fired from
- a barrel
- a map box or the floor
- the edge of the bounds, which are walls to rockets as to players

It blows up 0.05 m short of what it hit. One that's flown for
`ROCKET_LIFETIME_TICKS` without hitting anything blows up where it is.
Rockets aren't lag compensated: they meet players and vehicles where they
are on that tick. Players and vehicles move before rockets, so one coming
the other way can move over the point a rocket has reached. A rocket that
starts its move inside such a player's body box or a vehicle's box has hit
it, and blows up where it is. So does one that starts inside a barrel.

A rocket's blast hurts every living player on foot, every vehicle and every
barrel near it, the shooter included. What the rocket hit directly takes the weapon's
full damage (500). Everything else takes
`round(500 × (1 - d / SPLASH_RADIUS))`, nothing at `SPLASH_RADIUS` or
beyond, where `d` is the distance from the blast to:

- for a player, the nearest point of their collision box
- for a vehicle, the nearest point of its boxes
- for a barrel, the nearest point of its cylinder

The map shields a player if a map box or the floor is in the way of both
the line from the blast to that nearest point and the line to the middle
of their collision box. It shields a vehicle if one is in the way of the
line to its centre, and a barrel if one is in the way of the line to its
middle. So a blast kills a player at full health out to 2.8 m,
and destroys a whole car only with a direct hit. A kill is cause rocket, credited to the shooter, or to
the victim if the shooter has left. During intermission blasts do no
damage. Players inside vehicles are safe; their vehicle takes the damage.

## Vehicles

| ID | Name | Health | Boxes (centre; half size) | Wheels (centre at rest; radius) | Ride height |
|---|---|---|---|---|---|
| 1 | `car` | 500 | body (0, 0, 0; 1.0, 0.45, 2.1), cabin (0, 0.725, 0.2; 0.85, 0.275, 1.1) | (±0.85, -0.4, ±1.35); 0.35 | 0.75 |
| 2 | `tank` | 1500 | hull (0, 0, 0; 1.6, 0.5, 3.0), turret (0, 0.8, 0.3; 1.0, 0.3, 1.0) | (±1.3, -0.55, z) for z in -2.2, -1.1, 0, 1.1, 2.2; 0.35 | 0.9 |
| 3 | `plane` | 300 | fuselage (0, 0, 0; 0.6, 0.6, 3.5), wings (0, 0, -0.3; 5.0, 0.08, 0.9), tailplane (0, 0.2, 3.0; 1.8, 0.06, 0.45), fin (0, 1.0, 3.0; 0.06, 0.45, 0.45) | nose (0, -0.9, -2.5), main (±1.2, -0.9, 0.5); 0.3 | 1.2 |

| Vehicle | Gun | Fires | Every | Muzzles | Turret |
|---|---|---|---|---|---|
| `tank` | `rocket` | rockets at 50 m/s (2 × `ROCKET_SPEED`) | 192 ticks (3 s) | (0, 0.2, -3.6) in the turret's frame | pivot (0, 0.8, 0.3), pitch -0.1 to 0.5 |
| `plane` | `rifle` | hitscan shots | 6 ticks (10.7 a second) | (±2.5, 0, -1.3), one on each wing | none |

A vehicle's boxes and wheels are in its own frame: origin at its centre of
mass, X to its right, Y up, -Z forward. Its position on the wire is the
centre of mass and its orientation a unit quaternion. Shots, roadkills and
getting in go by its boxes, and clients draw them, so what you see is what
you can hit. The wheels are only drawn. A vehicle spawns at rest with its
centre `ride height` above its spawner, facing the spawner's yaw.

Each vehicle spawner has one vehicle. Every vehicle is in place when the
server starts and at the start of each round, whole, empty and in
`VEHICLE_COLOUR`.

**Only the server simulates vehicles.** Clients don't predict them; they
interpolate them from snapshots like other players (see Client prediction
and interpolation). So none of this section is mirrored in GDScript except
the shapes, the guns and `vehicle_distance`. Each tick the server steps
each vehicle in 8 substeps. Every kind is a rigid body on wheels:

- Each wheel's suspension is a ray down the vehicle's -Y from a mount
  point, the spring's length plus the wheel's radius long, against the
  map's boxes and hulls and the floor. A spring and damper push along the vehicle's
  up.
- A tyre on the ground holds against sliding: half its sideways slip each
  substep, and all of gravity's pull along the ground. Its pull is at most
  its grip times the weight on it.
- Throttle against the way it's rolling (faster than 0.5 m/s) brakes. With
  no throttle it coasts to a stop. With nobody driving it coasts too, until
  it's slower than 1 m/s, and then holds still.
- Points spread over the surfaces of its boxes, at most 0.75 m apart,
  collide with the map's boxes and hulls, the floor and the bounds (as
  walls). A point inside a box or hull goes out through its nearest face. An
  impulse stops each point going in, bouncing back 20% of hits faster than
  2 m/s, with friction 0.5, and the vehicle is pushed back out.

So vehicles take jumps, land on their wheels or roll over, and stay on their
roof or side until they're destroyed. The kinds differ like this:

- A car is 1200 kg. Its mounts are at (±0.85, -0.2, ±1.35), with 0.35 m
  springs (40000 N/m, 3500 N·s/m) and grip 0.9. All four wheels drive,
  3000 N each at full throttle, fading to nothing at 25 m/s forward or
  10 m/s in reverse; they brake at up to 6000 N a wheel and coast at 500 N.
  The front wheels turn toward the steering at 3 rad/s, at most 0.6 rad,
  halved at 12 m/s, so a fast car doesn't spin out on a tap.
- A tank is 8000 kg on ten wheels, mounted 0.2 m above where they're drawn,
  with 0.3 m springs (160000 N/m, 11000 N·s/m) and grip 1.0. Each drives at
  3600 N, fading to nothing at 12 m/s forward or 6 m/s in reverse; they
  brake at 8000 N and coast at 1600 N. Its tracks hold it against sliding
  sideways by its centre's speed rather than each wheel's, and no wheel
  steers: on the ground, steering turns it about its up at up to 1 rad/s
  (positive steer clockwise from above), getting there at 4 rad/s² times
  the fraction of its wheels on the ground. It turns on the spot. Its
  turret points along the driver's aim (`aim_dir` of their yaw and pitch)
  at once: yaw any way round, pitch clamped to the turret's.
- A plane is 1500 kg on three wheels, mounted 0.3 m above where they're
  drawn, with 0.4 m springs (100000 N/m, 8000 N·s/m) and grip 0.8. The
  wheels only roll (150 N) and throttle back brakes them (5000 N a wheel);
  with nobody flying it they brake. The nose wheel steers like a car's
  front wheels, at most 0.5 rad, halved at 8 m/s. A propeller pulls along
  its nose at 18000 N times the throttle, fading to nothing at 55 m/s, and
  with no throttle in the air it pulls at half. Above 120 m the pull fades
  to nothing at 140 m. Air drag is 0.00125 × speed² m/s² against its
  velocity, four times that with throttle back in the air. Going forward
  at 22 m/s or faster, the wings (in the air) hold it up against gravity
  along its up, and take out 3 times per second the part of its velocity
  across its nose, at most 80 m/s². Slower, both fade with the square of
  the speed, so it stalls and sinks.
- A plane turns its nose toward the pilot's aim: its heading about the
  world's up and its climb about the level line through its wings, each at
  3 rad/s per radian off, at most 1.2 rad/s. Steering rolls it at up to
  2.5 rad/s; otherwise it banks into the turn, 0.8 rad per rad/s of
  turning, at most 0.8 rad. Its spin closes 6 times per second of the gap
  to all that at 22 m/s, less when slower. On the ground it can only lift
  its nose, which is how it takes off. With nobody flying it, it holds its
  heading, levels its wings and points 0.2 rad below level (0.05 within
  6 m of the ground). While the point 60 m ahead of its nose is outside the
  bounds, it turns for the middle of the map instead.

Vehicles don't collide with players or with each other. A vehicle going at
least `ROADKILL_SPEED` kills (cause roadkill) every living player on foot
whose collision capsule it touches: points up the middle of their collision
box from `PLAYER_HALF_WIDTH` above their feet to `PLAYER_HALF_WIDTH` below
the top of their head, `PLAYER_HALF_WIDTH` thick. The kill goes to the
driver, or with nobody driving to the last player who drove it, or else the
victim. Slower vehicles pass through people.

A vehicle that hits the map faster than 10 m/s, along the contact normal,
takes 25 damage for every m/s over, blamed on the driver or the last
driver. Shots do their weapon's body damage.

A tank's or plane's driver holding fire fires its gun (see the table)
whenever it's ready: a shot or rocket from each muzzle, credited to the
driver, and then not again for its interval in server ticks. A muzzle is
in the turret's frame (turned by its yaw about the vehicle's Y through
its pivot, then tipped by its pitch) if it has one, and fires along that
frame's -Z, else in the vehicle's frame along its -Z. A plane's shots are
the rifle's, and a tank's rockets the rocket launcher's apart from their speed. Neither can hit
the vehicle that fired it, though a rocket's blast can. A vehicle with no health left
blows up: everyone inside dies (cause explosion), credited to whoever did
the damage that finished it, or with nobody to blame, to themselves. It's
gone until `VEHICLE_RESPAWN_TICKS` later, when it's back at its spawner.
During intermission vehicles take no damage and run nobody over.

Interact (button bit 2) is how players get in and out:

- A living player in a vehicle gets out. They land on the first spot that's
  inside the bounds and clear of map boxes: beside the vehicle's left
  (driver's) side, its right, behind it, in front, or on top. Its sides are
  `reach + PLAYER_HALF_WIDTH + 0.3` from its centre along its level right,
  where `reach` is how far its boxes go to the side, so out past a plane's
  wings; its ends likewise along its level forward. Their feet go
  `ride height` below its centre (not below the floor), or on top,
  `vel_y` 0. With nowhere clear they stay in. Out of a plane in the air,
  they fall. Nobody takes damage from falling.
- A player on foot picks up the nearest weapon in reach (see Weapons) or
  gets into the nearest vehicle within `VEHICLE_REACH`, whichever is
  nearer, the weapon on a tie. A weapon's distance is from the player's
  position to the spawner; a vehicle's from the middle of the player's
  collision box (`pos + (0, PLAYER_HEIGHT / 2, 0)`) to the nearest point of
  its boxes.

There's no limit on how many fit. The first in drives; the rest are
passengers, in seat order. When the driver gets out or dies, the next in
takes the wheel. Whenever someone takes the wheel the vehicle turns their
colour, and keeps it after they leave. Inside, a player's position is the
vehicle's centre, `vel_y` 0; they can't walk, swap weapons or be shot, nor
shoot their own weapons, and their model isn't drawn. The driver's
`move_x` steers (positive right) and `move_y` is the throttle (positive
forward), each clamped to -1..1; where they look (`yaw`, `pitch`) aims a
tank's turret and a plane's nose; and fire held fires its gun. The vehicle
keeps the driver's last controls on ticks with no input from them.

## Lag compensation

The client draws other players about 2 ticks in the past (see Client
prediction and interpolation), so it aims at where they were. Each `Input`
carries that time as `view_tick` plus `view_frac`/256: the interpolation
render tick when the input was made. `view_tick` 0 means "now", with no
rewind.

The server records every player's position, yaw, sprint and crouch flags and alive flag at the end of
each tick, for the last `MAX_REWIND_TICKS` ticks. Tracing a shot, it
clamps the view time to `[tick - MAX_REWIND_TICKS, tick]` and places each
other player there, interpolating linearly between the two recorded ticks
around it (yaw the short way round), the same way the client does. If the player was alive in one of
those ticks and dead in the other, or moved more than 3 m between them, it
uses the nearer tick instead. Sprinting and crouching come from the nearer tick too. A player hit this way must be alive and on
foot both at the view time and now; players in vehicles are recorded as if
dead. Vehicles are recorded and rewound the same way, rotation interpolated
by slerp, and one destroyed in either tick uses the nearer tick (so it
can't be hit if that's when it was destroyed). Map boxes and barrels don't
move and aren't rewound. Rockets aren't rewound either (see Rockets).

## Rounds

The server runs one game mode at a time (`server/src/mode.rs`, `trait
GameMode`), set with `--mode` (default `free-for-all`). The mode scores kills,
decides when a round ends, and says whether players play in teams. Every
mode has the same limits and weapons: which weapons are in the game and
which ones players spawn with, a primary in the first slot (in hand) and a
secondary in the second. Each mode has its own pair: `free-for-all` and
`turkey-hunt` a random primary and a pistol, the team modes a rifle and a
pistol. A weapon not in
the game is left out. The server sets them with `--weapons` (default
`pistol,rifle,sniper,rocket,grenade,shotgun`) and `--spawn-weapon`, which replaces the primary
(`none`, or `random` for a random one of them at each spawn). Neither the
primary nor the secondary can be the grenade, and random ones never are;
with grenades in the game, everyone also spawns with `SPAWN_GRENADES`.
`MapData.mode` names the mode. The modes:

- `free-for-all`: everyone for themselves. Each kill scores 1. The round
  ends when a
  player reaches the score limit (`--score-limit`, 0 for none; default 20),
  or at the time limit (`--time-limit`, default 600 s) with the leader
  winning, or a draw on a tie.
- `team-deathmatch`: two teams. Each kill scores 1 for the killer and 1 for
  their team. The round ends when a team reaches the score limit (default 100),
  or at the time limit with the leading team winning, or a draw on a tie.
- `capture-the-flag`: two teams, each with a flag at its base. A kill scores
  1 for the killer and nothing for the team; captures score for the team (see
  Objectives). The round ends like `team-deathmatch`'s, at a score limit of
  3 by default.
- `conquest`: two teams and the map's points. A kill scores 1 for the killer
  and nothing for the team; held points score for the team (see Objectives).
  The round ends like `team-deathmatch`'s, at a score limit of 100 by default.
- `turkey-hunt`: everyone for themselves, and one player is the turkey. Kills
  score nothing; each second as the turkey scores 1 (see Objectives). The
  round ends like `free-for-all`'s, at a score limit of 90 by default.

`capture-the-flag` needs a map with a flag for each team, and `conquest` one
with at least one point. The server won't start with `--mode` on a map
without them, and the web admin won't start a round on one.

Teams, by ID:

| ID | Name | Colour |
|---|---|---|
| 0 | `red` | `0xe6194b` |
| 1 | `blue` | `0x4363d8` |

In a team mode, the server puts each player who joins on the team with the
fewest players (of those, the one behind, then the lower ID), and picks the
teams again at the start of every round: strongest first, each player goes
to the team with the fewest players, or of those, the least total rating
(a bot counts as a player rated 1000 at `MAX_BOT_SKILL` and 200 less per
level below, down to skill 2; skills 0 and 1 count as 2). Teammates can't hurt each other: their shots, rockets, barrels,
roadkills and attacks on a vehicle with a teammate inside do no damage, and
a vehicle wrecked by a teammate (by crashing it) kills those inside as if
nobody were to blame. A player on a team spawns at a spawn for their team or
for any team (at any spawn if the map has neither), as far as it can from
living players on other teams. Clients draw everyone, and a vehicle their
driver, in their team's colour. Outside team modes nobody has a team and
every spawn is for anyone.

After a round comes an intermission (`--intermission`, default 10 s).
Players can move and shoot, but nothing does damage. Then scores reset to
zero, everyone respawns with the spawn loadout, every weapon spawner fills,
every health pack and barrel comes back, and the next round starts on the
same map.

Every round but the server's first starts with a countdown of
`COUNTDOWN_TICKS`, with `MatchState` phase 3 and `ends_at_tick` when the
fighting starts. Players are frozen, with snapshot flag bit 4 set: each
input sets their yaw and pitch and nothing else, not even the buttons the
next input tells presses by. Nothing does damage. Joining during the
countdown, a player is frozen too. When it's over the server sends phase 1,
and the time limit counts from then. Ending the round from the web admin
during the countdown scores it as a draw.

The web admin can also start a new round straight away, on any map in the
server's maps folder (`--maps`, default `maps`), in any mode, and with any
set of the weapons (at least one). Ratings are per mode, so switching modes
sends every player a `Scoreboard` with rating 0 until the server has looked
up their rating in the new one. Vehicles go back to that map's spawners. A round in progress ends there and isn't scored or saved.
Players spawn with `--spawn-weapon` if it's one of the new weapons, or else
the first of them in the order of the table in Weapons that isn't the
grenade, or with nothing in hand if the grenade is all there is. The server sends
everyone `MapData`, even for the same map, and then on that tick `Spawned`
for every player, `MatchState`, `Scoreboard` and `Pickups`. Clients rebuild
the world from the new `MapData` as they do on joining.

The web admin's settings page changes the score limit, time limit and
intermission while the server runs, along with the bots' lobby size and
skill range (see Bots). New limits apply to the round or intermission under
way, and the server sends everyone a fresh `MatchState` with them. A round
already past a new limit ends on the next tick, scored. A new skill range
sends every bot a new `BotSkill` at once.

## Objectives

The objective modes keep their objectives' state, and send it in every
`Snapshot` (see Server → client). Their news goes to everyone in `Objective`.
Objectives move and score only while a round is being played (not in the
countdown or intermission), checked once a tick after everyone has moved and
kills are counted, players in ID order. Every round starts with them reset:
flags home, points held by nobody, nobody the turkey.

Capture the flag. A living player on foot touches a flag when their position
is within `FLAG_RADIUS` of the flag's on X and Z, and from 1 m below it to 2 m
above. Touching the other team's flag, at its base or lying dropped, picks it
up (`Objective` flag taken); the flag is then wherever its carrier is.
Touching their own base, with the other team's flag and their own flag home,
captures: 1 for their team, 5 for them, and the flag goes home (flag
captured). Touching their own flag where it lies returns it home: 2 for them
(flag returned). A carrier who dies, leaves or gets into a vehicle drops the
flag (flag dropped) on the first thing below where they were, inside the
bounds. A flag lying `FLAG_RETURN_TICKS` goes home by itself (flag returned,
nobody).

Conquest. A living player, on foot or in a vehicle, is on a point when their
position is within `POINT_RADIUS` of it on X and Z, and from 1 m below it to
`POINT_HEIGHT` above. Each point has an owner (nobody at first), and may have
a capturer and a progress, from 0 to `CAPTURE_TICKS`. Each tick, with players
of one team only on it: a team that doesn't own it and isn't pushing back the
other team's capture becomes the capturer and adds one per player on it, at
most 3, and at `CAPTURE_TICKS` it owns the point (point captured), the
progress goes back to 0, and each of its players there scores 3. Otherwise
(the owner, or a team the other is capturing from) the progress goes down by
one per player, at most 3; at 0 the capturer is the team there if it doesn't
own the point, or else nobody. With nobody on it, the progress goes down by 1;
at 0 there's no capturer. With both teams on it, nothing changes. An owned
point scores 1 for its owner every `POINT_SCORE_TICKS` from when it was taken.

Turkey hunt. Nobody is the turkey until a player kills someone else; then the
killer is (`Objective` turkey). Whoever kills the turkey becomes the turkey. A
turkey who kills themselves or dies with nobody to blame, or leaves, leaves
nobody the turkey. Each `TICK_RATE` ticks the same player has been the turkey
scores them 1.

## Bots

Bots are clients like any other: they connect over ENet, get the same
messages, and send one `Input` per tick. They set the bot flag in `Hello`,
and their names end with `BOT_SUFFIX`, ignoring ASCII case, as nobody
else's may. The server rejects a `Hello` that breaks that rule with
`Reject(BadName)`.

The server picks each bot's skill, from 0 to `MAX_BOT_SKILL`, at random
in its range (`--bot-skill`, default 3 to 8). It tells the bot in
`BotSkill` straight after `Welcome`, and picks again for every bot at the
start of every round, with a `BotSkill` on the tick the round starts.
Skill 0 stands still, 1 walks about without shooting, and 10 is about as
good as a person.

The server also starts bots of its own (`--lobby`, default 8): while at
least one player who isn't a bot is in the game, or a spectator is
watching, it adds bots until there are that many players, counting bots
that joined by themselves, and drops one of its own whenever someone else
joins. A player joining a full game takes a bot's place. Once nobody but
bots is playing and nobody is watching, the server's bots leave too. Bots
have no rating and aren't saved: a round's record leaves them out, and has
no winner if a bot won.

## Spectators

A spectator watches the game without being in it. It sets the spectator
flag in `Hello` and gets `Welcome` with `player_id` 0xff, then every
message a player gets: `MapData`, `MatchState`, `Pickups`, `PlayerJoined`
for everyone in the game and a `Scoreboard` straight away, then every
broadcast and a `Snapshot` each tick with `last_input_seq` 0. It has no
player ID, so it isn't in snapshots, scoreboards or `PlayerJoined`, and
players never hear about it. Its name must be valid and mustn't be a
bot's, but needn't be free, since nobody sees it and the server saves
nothing for it. The server ignores its `Input`. Spectators don't take
player slots: up to `MAX_SPECTATORS` can watch however full the game is,
and one more gets `Reject(ServerFull)`. A `Hello` with both the bot and
spectator flags gets `Reject(ProtocolError)`.

## Client → server

| ID | Name | Ch | Fields |
|---|---|---|---|
| 0x01 | `Hello` | 1 | `u16 version`, `str name`, `u32 colour`, `u8 flags` (bit 0: bot, bit 1: spectator), `u8×16 id` |
| 0x10 | `Input` | 0 | `u32 seq`, `f32 move_x`, `f32 move_y`, `f32 yaw`, `f32 pitch`, `u16 buttons`, `u32 view_tick`, `u8 view_frac` |
| 0x16 | `Rename` | 1 | `str name` |

`Hello` must be the first message. The server answers with `Welcome` or
`Reject`.

`Hello.id` is the player's UUID, its 16 bytes in the order they're written.
All zeros means none. The client makes one on its first run and keeps it;
the database knows a person by it, not their name, so names can change. A
person (neither flag) must send one, or gets `Reject(ProtocolError)`, and
one already in the game gets `Reject(IdTaken)`. The server ignores a bot's
or spectator's.

Colours are `0x00RRGGBB`. `Hello.colour` is the player's chosen model colour,
or `0xFFFFFFFF` for "no choice". The server saves a chosen colour for the
player's ID. With no choice it starts the player on a default (a fixed palette
indexed by player ID), then switches to the saved colour, if there is one,
with `PlayerColour` once the database answers. `flags` bit 0 says the
client is a bot (see Bots), and bit 1 that it only watches (see
Spectators).

A person in the game can change their name with `Rename`. The server checks
it like a name in `Hello` (bad name, or name taken by someone else) and
answers that player alone with `RenameRefused`, or saves it for their ID and
sends `PlayerRenamed` to everyone, spectators and the player included. The
same name again does nothing. The server ignores a `Rename` from a bot or a
spectator.

The client sends one `Input` per client tick, with `seq` starting at 1 and
going up by 1 each time. The server queues them per player and simulates one
per server tick, so every input is simulated once. It keeps at most 8 queued
and drops the oldest past that. Inputs with `seq` at or below the last one
queued are dropped. `buttons`: bit 0 jump, bit 1 fire, bit 2 interact,
bit 3 swap, bit 4 sprint, bit 5 crouch, bit 6 zoom, bit 7 reload, bit 8 throw, all meaning "held this tick". While a player drives,
`move_x` and `move_y` steer and accelerate, `yaw` and `pitch` aim, and fire
fires the vehicle's gun (see Vehicles). A press is a bit that's set and wasn't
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
| 0x02 | `Welcome` | 1 | `u8 player_id` (0xff = spectating), `u16 tick_rate`, `u32 server_tick` |
| 0x03 | `Reject` | 1 | `u8 reason` |
| 0x04 | `PlayerJoined` | 1 | `u8 player_id`, `str name`, `u32 colour` |
| 0x05 | `PlayerLeft` | 1 | `u8 player_id` |
| 0x06 | `ShotFired` | 1 | `u8 shooter`, `f32×3 origin`, `f32×3 end`, `u8 hit` (0xff = no player), `u8 headshot` (1 if `hit` was in the head), `u8 weapon`, `u8 vehicle` (the vehicle it hit, 0xff = none) |
| 0x07 | `Killed` | 1 | `u8 killer`, `u8 victim`, `u8 cause` (0 shot, 1 roadkill, 2 explosion, 3 rocket, 4 barrel, 5 grenade) |
| 0x08 | `MapData` | 1 | `str map_name`, `str mode`, `u32 hash`, `u32 length`, then `length` bytes of map text |
| 0x09 | `Spawned` | 1 | `u8 player_id`, `f32×3 pos`, `f32 yaw` |
| 0x0A | `Scoreboard` | 1 | `u8 count`, then `count` × (`u8 player_id`, `i16 score`, `u16 kills`, `u16 deaths`, `u16 rating`, `u8 team` (0xff = none)), then `u8 team_count` and `team_count` × `i16 team_score` |
| 0x0B | `MatchState` | 1 | `u8 phase` (1 playing, 2 intermission, 3 countdown), `u32 ends_at_tick`, `i16 score_limit`, `u8 winner` (0xff = none or draw), `u8 winning_team` (0xff = none or draw) |
| 0x0C | `PlayerColour` | 1 | `u8 player_id`, `u32 colour` |
| 0x0D | `Pickups` | 1 | `u8 count`, then `count` × `u8 weapon` (0 = empty), then `u8 health_count` and `health_count` × `u8` (1 = there, 0 = taken), then `u8 barrel_count` and `barrel_count` × `u8` (1 = there, 0 = blown up) |
| 0x0E | `VehicleDestroyed` | 1 | `u8 vehicle`, `f32×3 pos` |
| 0x0F | `RocketFired` | 1 | `u16 rocket`, `u8 shooter`, `u32 tick`, `f32×3 origin`, `f32×3 dir`, `f32 speed` (m/s) |
| 0x11 | `RocketExploded` | 1 | `u16 rocket`, `f32×3 pos`, `u8 hit` (1 if the blast reached a player other than the shooter) |
| 0x12 | `BotSkill` | 1 | `u8 skill` (only to bots; see Bots) |
| 0x13 | `BarrelExploded` | 1 | `u8 barrel`, `f32×3 pos` (its middle, where the blast is) |
| 0x14 | `Objective` | 1 | `u8 kind` (0 flag taken, 1 flag dropped, 2 flag returned, 3 flag captured, 4 point captured, 5 turkey), `u8 who` (a player, or for kind 4 a team; 0xff = nobody), `u8 index` (the flag or point, 0xff for kind 5) |
| 0x15 | `GrenadeExploded` | 1 | `u16 grenade`, `f32×3 pos`, `u8 hit` (1 if the blast reached a player other than the thrower) |
| 0x17 | `PlayerRenamed` | 1 | `u8 player_id`, `str name` |
| 0x18 | `RenameRefused` | 1 | `u8 reason` (a `Reject` reason: 3 bad name or 5 name taken) |
| 0x20 | `Snapshot` | 0 | `u32 tick`, `u32 last_input_seq`, `u8 count`, then `count` × (`u8 player_id`, `f32×3 pos`, `f32 vel_y`, `f32 yaw`, `f32 pitch`, `u8 health`, `u8 flags`, `u8×2 weapons`, `u8×2 cooldowns`, `u8 spray`, `u8×2 clip`, `u8×2 spare`, `u8 reload`, `u8 grenades`, `u8 vehicle` (0xff = on foot), `u8 seat`), then `u8 vehicle_count` and `vehicle_count` × (`u8 id`, `u8 kind`, `f32×3 pos`, `f32×4 rotation` (x, y, z, w), `u16 health`, `u32 colour`, `f32×2 aim`), then `u8 turkey` (0xff = nobody), `u8 flag_count` × (`u8 carrier` (0xff = none), `u8 home` (1 at its base), `f32×3 pos`), `u8 point_count` × (`u8 owner`, `u8 capturer` (team IDs, 0xff = none), `u8 progress` (0 to 255 of `CAPTURE_TICKS`, rounded down)), then `u8 grenade_count` × (`u16 id`, `f32×3 pos`) |

Snapshot `flags`: bit 0 alive, bit 1 the second weapon slot is in hand,
bit 2 sprinting, bit 3 crouched (both as the last simulated input left them),
bit 4 frozen by the round's countdown, bit 5 zoomed (as the last simulated
input left them).
`weapons` are the two slots' weapon IDs (0 = empty) and `cooldowns` each
slot's inputs left before it can fire. `spray` is the shots fired since fire
was last let go (see Weapons). `clip` and `spare` are each slot's rounds
in the clip and spare rounds, and `reload` the inputs left until the weapon
in hand finishes reloading (0 when it isn't). `grenades` is how many
grenades they carry. A player's `vehicle` is the one
they're in and `seat` their place in it (0 drives).

A snapshot lists every vehicle that isn't destroyed. A vehicle's `id` is its
spawner's index in the map text. `aim` is its turret's yaw (positive left)
and pitch (positive up) in its own frame, both 0 for vehicles without one. `VehicleDestroyed` goes to everyone on the
tick a vehicle blows up, before the `Killed` for anyone inside, so clients
can draw the explosion where it was.

`Killed.cause` 0 means the killer's last hit, which a `ShotFired` reported
with its weapon and whether it was a headshot. 1 is a roadkill, 2 a
vehicle blowing up with the victim inside (see Vehicles), 3 a rocket
(see Rockets), 4 a barrel's blast (see Barrels) and 5 a grenade's (see
Grenades). With nobody to blame,
`killer` is the victim.

`RocketFired` goes to everyone when a rocket is launched, and
`RocketExploded` when it blows up, before any `Killed` it causes. Every
rocket ends with exactly one `RocketExploded`, except those in flight when
the map changes. Rocket IDs count up from 0 and wrap at 65536. `tick` is
the server tick the rocket was at `origin`, so clients can place it on any
later tick (see Rockets) without it being in snapshots.

A snapshot's objectives are the mode's (see Objectives): `turkey` in
`turkey-hunt`, every map flag in map order in `capture-the-flag`, and every
map point in map order in `conquest`. Other modes send 0xff and no flags or
points. A flag's `pos` is where it is: its base, where it lies, or its
carrier's position. Flag and point indices count `flag` and `point` lines
in map order.

`Objective` goes to everyone when something happens to an objective (see
Objectives), on that tick: flag taken by `who`, dropped by `who` (its
carrier), returned by `who` or (0xff) by itself, captured by `who`; point
`index` captured by team `who`; `who` is the new turkey, or nobody. One
that comes from a kill comes after that `Killed`.

`GrenadeExploded` goes to everyone when a grenade blows up, before any
`Killed` its blast causes, and every grenade ends with exactly one, except
those on their way when the map changes. Grenade IDs count up from 0 and
wrap at 65536. A snapshot lists every grenade on its way, in the order
they were thrown, where it is at the end of that tick.

`BarrelExploded` goes to everyone when a barrel blows up, before any
`Killed` its blast causes. `barrel` is its index among the map's barrels.

`Pickups` lists what each of the map's weapon spawners holds, in the order
they appear in the map text, then whether each of its health packs is
there, then whether each of its barrels is, also in map order. A client
drops one whose counts don't match its own parse of the map.

`Reject` reasons: 1 version mismatch, 2 server full, 3 bad name (empty,
over `MAX_NAME_BYTES`, a space at either end, control characters, or
against the rule for bots' names in Bots), 4 protocol error, 5 name taken
(someone in the game has the same name, ignoring ASCII case), 6 kicked by
an admin, 7 ID taken (someone in the game has the same `Hello.id`). The server disconnects the peer right after sending it.
`Kicked` and `ProtocolError` (flooding) can also arrive after `Welcome`;
the server then sends `PlayerLeft` for that player to everyone else.

`Scoreboard.team` is the player's team in a team mode (see Rounds), and
`team_score` each team's score by team ID, none outside team modes. A
`Scoreboard` goes out whenever anyone's team changes. In `MatchState`,
`winner` is the player who won the round and `winning_team` the team; a
round has one or the other, or neither after a draw.

`Scoreboard.rating` is the player's rating for the current mode, rounded.
It's 0 while the server is still looking it up, or when the server runs
without a database. It changes at the end of each round.

After `Welcome` (and to a bot, `BotSkill`), the server sends `MapData`,
`MatchState`, `Pickups`, then `PlayerJoined` for every player already in
the game, including the new player. It broadcasts the new player's
`PlayerJoined` to the others. On the next tick everyone gets the new
player's `Spawned` and a `Scoreboard`.
`PlayerLeft` goes to everyone when a player disconnects. `PlayerColour` goes
to everyone when a player's colour changes after `PlayerJoined`. `Pickups`
goes to everyone at the end of any tick in which a weapon was picked up, a
spawner filled, a health pack was taken or came back, or a barrel blew up
or came back.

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
server's `pos`, `vel_y`, weapons, slot in hand, cooldowns, spray, clips,
spare rounds, reload and grenades, drops inputs
up to `last_input_seq`, and replays the rest. It tells presses from holds
in the replay using the buttons of input `last_input_seq`, which is the
input the server last simulated. Swaps, shots, reloads and the grenade
count going down on a throw are predicted this way; pickups (ammo included) aren't, since they depend on other players, so a picked-up weapon
shows up with the snapshot that acks the press. Health isn't predicted at
all: it comes from snapshots, health packs included. Getting into or out of a
vehicle isn't predicted either, and a player inside one isn't predicted at
all: its snapshots place them. Prediction error only counts for inputs
where both the prediction and the server had the player on foot. Remote
players and vehicles render 2 ticks (~31 ms) behind the newest snapshot,
interpolated between the two snapshots around that time (a vehicle's
rotation by slerp). A jump over 3 m between snapshots is treated as a
respawn and not interpolated. Clients draw only the vehicles in the newest
snapshot. Rockets aren't predicted. Clients draw other players' rockets at
the render tick, like remote players, and their own 2 ticks further on,
about where their predicted player is, so they leave from where the
player stands. A rocket's blast is drawn when the drawn rocket gets to
where `RocketExploded` put it. Grenades aren't predicted either: clients
draw every grenade, their own too, at the render tick between the two
snapshots around it, and its blast when `GrenadeExploded` comes.
