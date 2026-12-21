## Wire format. Mirrors protocol/PROTOCOL.md and server/src/protocol.rs; keep
## all three in sync.

const PROTOCOL_VERSION := 0
const TICK_RATE := 64
const MAX_PLAYERS := 32
## Spectators watch without a player ID, so they don't count toward MAX_PLAYERS.
const MAX_SPECTATORS := 4
const MAX_NAME_BYTES := 16
const MOVE_SPEED := 6.0
## Sprinting (held, moving forward, not crouched or zoomed), crouched and
## zoomed speeds.
const SPRINT_SPEED := 9.0
const CROUCH_SPEED := 3.0
const ZOOM_SPEED := 3.5
const MAX_PITCH := 1.55
## A burst's spray stops climbing after this many shots.
const SPRAY_SHOTS := 8
const GRAVITY := 20.0
const JUMP_SPEED := 7.0
const EYE_HEIGHT := 1.6
const PLAYER_HALF_WIDTH := 0.4
const PLAYER_HEIGHT := 1.8
## Steps and slopes; see protocol.rs.
const STEP_HEIGHT := 0.3
const WALKABLE_NORMAL_Y := 0.7
## Hitboxes; see protocol.rs. Body box turned with yaw, head sphere on top.
const BODY_HEIGHT := 1.4
const BODY_HALF_WIDTH := 0.3
const BODY_HALF_DEPTH := 0.2
const HEAD_RADIUS := 0.2
## Crouched, the eye, the head and the top of the body box are this much
## lower. The movement collision box doesn't change.
const CROUCH_DROP := 0.7
## Sprinting, the head and the body box above CROUCH_DROP lean forward this
## far (radians) about a level line through the body at that height.
const SPRINT_LEAN := 0.35
const MAX_HEALTH := 100
const PICKUP_RADIUS := 1.5
const WEAPON_RESPAWN_TICKS := 10 * TICK_RATE
## Health packs; see protocol.rs. A pack's box is HEALTH_PACK_HALF_WIDTH
## either side of its position on X and Z and HEALTH_PACK_HEIGHT tall, and a
## hurt player whose collision box touches it takes it.
const HEALTH_PACK_HALF_WIDTH := 0.3
const HEALTH_PACK_HEIGHT := 0.8
const HEALTH_RESPAWN_TICKS := 20 * TICK_RATE
## Explosive barrels; see protocol.rs. An upright cylinder BARREL_RADIUS
## wide and BARREL_HEIGHT tall standing on its position, which blows up like
## a rocket once it's taken BARREL_HEALTH damage.
const BARREL_RADIUS := 0.3
const BARREL_HEIGHT := 1.0
const BARREL_HEALTH := 50
const BARREL_RESPAWN_TICKS := 30 * TICK_RATE
const RESPAWN_TICKS := 3 * TICK_RATE
## How long players wait, frozen, before a round's fighting starts.
const COUNTDOWN_TICKS := 10 * TICK_RATE
## Vehicles; see protocol.rs. Players get in from VEHICLE_REACH of one, and
## one going ROADKILL_SPEED (m/s) kills anyone on foot it touches.
const VEHICLE_REACH := 1.5
const ROADKILL_SPEED := 6.0
const VEHICLE_RESPAWN_TICKS := 15 * TICK_RATE
## A vehicle's colour until someone drives it.
const VEHICLE_COLOUR := 0x808080
## Rockets; see protocol.rs. They fly straight at ROCKET_SPEED (m/s; a
## tank's go at its gun's `rocket_speed`), blow up after
## ROCKET_LIFETIME_TICKS if nothing stops them, and their blast reaches
## SPLASH_RADIUS (m).
const ROCKET_SPEED := 25.0
const ROCKET_LIFETIME_TICKS := 5 * TICK_RATE
const SPLASH_RADIUS := 3.5
## Grenades; see protocol.rs. Thrown from the eye at GRENADE_SPEED (m/s),
## they bounce about and blow up GRENADE_FUSE_TICKS after the throw,
## hurting what's within GRENADE_RADIUS (m). Players spawn with
## SPAWN_GRENADES when the game uses them.
const GRENADE_SPEED := 34.0
const GRENADE_FUSE_TICKS := 5 * TICK_RATE / 2
const GRENADE_RADIUS := 5.0
const SPAWN_GRENADES := 1
## Every bot's name ends with this, and no one else's may.
const BOT_SUFFIX := "(bot)"
## Capture the flag; see protocol.rs. A living player on foot touches a
## flag within FLAG_RADIUS of it on X and Z, and a dropped one goes home
## after FLAG_RETURN_TICKS.
const FLAG_RADIUS := 1.5
const FLAG_RETURN_TICKS := 30 * TICK_RATE
## Conquest; see protocol.rs. A living player within POINT_RADIUS of a point
## on X and Z, from 1 m below it to POINT_HEIGHT above, is on it. One player
## takes it in CAPTURE_TICKS, and a held point scores every POINT_SCORE_TICKS.
const POINT_RADIUS := 5.0
const POINT_HEIGHT := 3.0
const CAPTURE_TICKS := 10 * TICK_RATE
const POINT_SCORE_TICKS := 10 * TICK_RATE

const BTN_JUMP := 1 << 0
const BTN_FIRE := 1 << 1
## Picks up a weapon, or gets into or out of a vehicle.
const BTN_INTERACT := 1 << 2
const BTN_SWAP := 1 << 3
const BTN_SPRINT := 1 << 4
const BTN_CROUCH := 1 << 5
## Aiming down the sights: slower, no sprinting, no hip spread.
const BTN_ZOOM := 1 << 6
## Reloads the weapon in hand, if its clip isn't full and it has spare rounds.
const BTN_RELOAD := 1 << 7
## Throws a grenade, if the player has one.
const BTN_THROW := 1 << 8
const FLAG_ALIVE := 1 << 0
## The player has their second weapon slot in hand.
const FLAG_SECOND_SLOT := 1 << 1
const FLAG_SPRINTING := 1 << 2
const FLAG_CROUCHED := 1 << 3
## The round is counting down: the player can look around but not move,
## shoot or interact.
const FLAG_FROZEN := 1 << 4
const FLAG_ZOOMED := 1 << 5
const NO_PLAYER := 0xff
const NO_TEAM := 0xff
## Teams by ID, as in maps' spawns and the scoreboard: their name and the
## colour every player on the team is drawn in.
const TEAMS := [{"name": "red", "colour": 0xe6194b}, {"name": "blue", "colour": 0x4363d8}]
## The team of an `ffa` spawn in a parsed map: only for modes without teams.
const SPAWN_FFA := -2
const NO_VEHICLE := 0xff
const PHASE_PLAYING := 1
const PHASE_INTERMISSION := 2
const PHASE_COUNTDOWN := 3
const DEFAULT_PORT := 7777

const CH_UNRELIABLE := 0
const CH_RELIABLE := 1
const CHANNEL_COUNT := 2

const ID_HELLO := 0x01
const ID_WELCOME := 0x02
const ID_REJECT := 0x03
const ID_PLAYER_JOINED := 0x04
const ID_PLAYER_LEFT := 0x05
const ID_SHOT_FIRED := 0x06
const ID_KILLED := 0x07
const ID_MAP_DATA := 0x08
const ID_SPAWNED := 0x09
const ID_SCOREBOARD := 0x0a
const ID_MATCH_STATE := 0x0b
const ID_PLAYER_COLOUR := 0x0c
const ID_PICKUPS := 0x0d
const ID_VEHICLE_DESTROYED := 0x0e
const ID_ROCKET_FIRED := 0x0f
const ID_INPUT := 0x10
const ID_ROCKET_EXPLODED := 0x11
## Only bots get it; see protocol.rs.
const ID_BOT_SKILL := 0x12
const ID_BARREL_EXPLODED := 0x13
const ID_OBJECTIVE := 0x14
const ID_GRENADE_EXPLODED := 0x15
const ID_RENAME := 0x16
const ID_PLAYER_RENAMED := 0x17
const ID_RENAME_REFUSED := 0x18
const ID_SNAPSHOT := 0x20

## `Objective` events. `who` is a player, except for OBJ_POINT_CAPTURED,
## where it's a team; `index` is a flag's or point's index in the map.
const OBJ_FLAG_TAKEN := 0
const OBJ_FLAG_DROPPED := 1
## `who` is -1 when it lay there too long.
const OBJ_FLAG_RETURNED := 2
const OBJ_FLAG_CAPTURED := 3
const OBJ_POINT_CAPTURED := 4
## `who` is the new turkey, or -1 for nobody.
const OBJ_TURKEY := 5

## Weapon IDs as on the wire. WEAPON_NONE is an empty slot or spawner.
const WEAPON_NONE := 0
const WEAPON_PISTOL := 1
const WEAPON_RIFLE := 2
const WEAPON_SNIPER := 3
const WEAPON_ROCKET := 4
## Thrown with its own button, never held in a slot.
const WEAPON_GRENADE := 5
const WEAPON_SHOTGUN := 6
## Stats by weapon ID; see protocol.rs. `automatic` weapons fire whenever
## they can while fire is held; the others need a new press per shot.
## `fire_interval` is the simulated inputs after a shot before the next.
## `rocket` weapons fire rockets rather than hitscan shots. `spray` is the
## radians each shot of a burst climbs above the last (see SPRAY_SHOTS).
## `range` is the metres a hitscan shot reaches. `hip_spread` is the radians
## a shot fired from the hip (not zoomed) can stray (see Movement.hip_spread).
## `clip` is the rounds a full clip holds, `spare` the most spare rounds a
## player carries (for the grenade, the most grenades), and `reload` the
## simulated inputs a reload takes. Each round fires `pellets` hitscan shots,
## spread up to `pellet_spread` radians round the aim (see
## Movement.pellet_offset).
const WEAPONS := {
	WEAPON_PISTOL: {"name": "pistol", "damage": 50, "headshot_damage": 100, "automatic": false, "fire_interval": 17, "rocket": false, "spray": 0.0, "range": 100.0, "hip_spread": 0.025, "clip": 12, "spare": 48, "reload": 96, "pellets": 1, "pellet_spread": 0.0},
	WEAPON_RIFLE: {"name": "rifle", "damage": 20, "headshot_damage": 40, "automatic": true, "fire_interval": 7, "rocket": false, "spray": 0.004, "range": 150.0, "hip_spread": 0.035, "clip": 30, "spare": 120, "reload": 128, "pellets": 1, "pellet_spread": 0.0},
	WEAPON_SNIPER: {"name": "sniper", "damage": 100, "headshot_damage": 200, "automatic": false, "fire_interval": 128, "rocket": false, "spray": 0.0, "range": 300.0, "hip_spread": 0.1, "clip": 5, "spare": 20, "reload": 192, "pellets": 1, "pellet_spread": 0.0},
	WEAPON_ROCKET: {"name": "rocket", "damage": 500, "headshot_damage": 500, "automatic": true, "fire_interval": 96, "rocket": true, "spray": 0.0, "range": 100.0, "hip_spread": 0.03, "clip": 1, "spare": 4, "reload": 96, "pellets": 1, "pellet_spread": 0.0},
	WEAPON_GRENADE: {"name": "grenade", "damage": 200, "headshot_damage": 200, "automatic": false, "fire_interval": 0, "rocket": false, "spray": 0.0, "range": 0.0, "hip_spread": 0.0, "clip": 0, "spare": 3, "reload": 0, "pellets": 1, "pellet_spread": 0.0},
	WEAPON_SHOTGUN: {"name": "shotgun", "damage": 15, "headshot_damage": 30, "automatic": false, "fire_interval": 32, "rocket": false, "spray": 0.0, "range": 40.0, "hip_spread": 0.02, "clip": 6, "spare": 24, "reload": 128, "pellets": 9, "pellet_spread": 0.06},
}

## Vehicle kinds as on the wire, and their stats; see protocol.rs. `boxes`
## are [centre, half size] in the vehicle's frame, which has its origin at
## the centre of mass and -Z forward. Shots hit them, and the client draws
## them: a car's body then cabin, a tank's hull then turret, a plane's
## fuselage, wings, tailplane and fin. `wheels` are wheel centres at rest.
## `gun` is what the driver fires, or null: its weapon, the server ticks
## between shots, how fast its rockets fly (m/s), and its muzzles, in the turret's frame if it has a
## `turret` (which turns about the vehicle's Y through `pivot` and tips
## within `pitch`) and otherwise the vehicle's.
const VEHICLE_CAR := 1
const VEHICLE_TANK := 2
const VEHICLE_PLANE := 3
const VEHICLES := {
	VEHICLE_CAR: {
		"name": "car", "health": 500,
		"boxes": [[Vector3(0, 0, 0), Vector3(1.0, 0.45, 2.1)], [Vector3(0, 0.725, 0.2), Vector3(0.85, 0.275, 1.1)]],
		"wheels": [Vector3(-0.85, -0.4, -1.35), Vector3(0.85, -0.4, -1.35), Vector3(-0.85, -0.4, 1.35), Vector3(0.85, -0.4, 1.35)],
		"wheel_radius": 0.35, "ride_height": 0.75, "gun": null,
	},
	VEHICLE_TANK: {
		"name": "tank", "health": 1500,
		"boxes": [[Vector3(0, 0, 0), Vector3(1.6, 0.5, 3.0)], [Vector3(0, 0.8, 0.3), Vector3(1.0, 0.3, 1.0)]],
		"wheels": [
			Vector3(-1.3, -0.55, -2.2), Vector3(1.3, -0.55, -2.2), Vector3(-1.3, -0.55, -1.1), Vector3(1.3, -0.55, -1.1),
			Vector3(-1.3, -0.55, 0.0), Vector3(1.3, -0.55, 0.0), Vector3(-1.3, -0.55, 1.1), Vector3(1.3, -0.55, 1.1),
			Vector3(-1.3, -0.55, 2.2), Vector3(1.3, -0.55, 2.2),
		],
		"wheel_radius": 0.35, "ride_height": 0.9,
		"gun": {
			"weapon": WEAPON_ROCKET, "fire_interval": 192, "rocket_speed": ROCKET_SPEED * 2,
			"muzzles": [Vector3(0, 0.2, -3.6)],
			"turret": {"pivot": Vector3(0, 0.8, 0.3), "pitch": Vector2(-0.1, 0.5)},
		},
	},
	VEHICLE_PLANE: {
		"name": "plane", "health": 300,
		"boxes": [
			[Vector3(0, 0, 0), Vector3(0.6, 0.6, 3.5)], [Vector3(0, 0, -0.3), Vector3(5.0, 0.08, 0.9)],
			[Vector3(0, 0.2, 3.0), Vector3(1.8, 0.06, 0.45)], [Vector3(0, 1.0, 3.0), Vector3(0.06, 0.45, 0.45)],
		],
		"wheels": [Vector3(0, -0.9, -2.5), Vector3(-1.2, -0.9, 0.5), Vector3(1.2, -0.9, 0.5)],
		"wheel_radius": 0.3, "ride_height": 1.2,
		"gun": {
			"weapon": WEAPON_RIFLE, "fire_interval": 6, "rocket_speed": 0.0,
			"muzzles": [Vector3(-2.5, 0, -1.3), Vector3(2.5, 0, -1.3)],
			"turret": null,
		},
	},
}

## What killed a player, in Killed.
const KILL_SHOT := 0
const KILL_ROADKILL := 1
const KILL_EXPLOSION := 2
const KILL_ROCKET := 3
const KILL_BARREL := 4
const KILL_GRENADE := 5

## Colours are 0xRRGGBB ints. NO_COLOUR in Hello means "no choice": the
## server uses the colour saved for the name, or a default.
const NO_COLOUR := 0xffffffff
## Hello flags.
const HELLO_BOT := 1 << 0
const HELLO_SPECTATOR := 1 << 1

const REJECT_VERSION_MISMATCH := 1
const REJECT_SERVER_FULL := 2
const REJECT_BAD_NAME := 3
const REJECT_PROTOCOL_ERROR := 4
const REJECT_NAME_TAKEN := 5
const REJECT_KICKED := 6
const REJECT_ID_TAKEN := 7

const SNAPSHOT_HEADER_BYTES := 10
const SNAPSHOT_ENTITY_BYTES := 40
const SNAPSHOT_VEHICLE_BYTES := 44
const SNAPSHOT_FLAG_BYTES := 14
const SNAPSHOT_POINT_BYTES := 3
const SNAPSHOT_GRENADE_BYTES := 14


static func reject_text(reason: int) -> String:
	match reason:
		REJECT_VERSION_MISMATCH: return "client and server versions differ"
		REJECT_SERVER_FULL: return "server is full"
		REJECT_BAD_NAME: return "name must be 1-%d bytes, not start or end with a space, and not end in %s" % [MAX_NAME_BYTES, BOT_SUFFIX]
		REJECT_PROTOCOL_ERROR: return "protocol error"
		REJECT_NAME_TAKEN: return "someone in the game already has that name"
		REJECT_KICKED: return "an admin kicked you"
		REJECT_ID_TAKEN: return "you're already in this game, from another window with the same settings"
	return "unknown reason %d" % reason


## A weapon's ID from its name, or -1 if there's no such weapon.
static func weapon_id(weapon_name: String) -> int:
	for id in WEAPONS:
		if WEAPONS[id].name == weapon_name:
			return id
	return -1


## A team's ID from its name, or -1 if there's no such team.
static func team_id(team_name: String) -> int:
	for id in TEAMS.size():
		if TEAMS[id].name == team_name:
			return id
	return -1


## A vehicle kind from its name, or -1 if there's no such vehicle.
static func vehicle_kind(kind_name: String) -> int:
	for kind in VEHICLES:
		if VEHICLES[kind].name == kind_name:
			return kind
	return -1


## Distance from `p` to the nearest point of the boxes of a vehicle of
## `kind` at `pos` turned by `rot`, 0 inside. Mirrors vehicle::distance on
## the server.
static func vehicle_distance(kind: int, pos: Vector3, rot: Quaternion, p: Vector3) -> float:
	var local := rot.inverse() * (p - pos)
	var best := INF
	for b in VEHICLES[kind].boxes:
		var out: Vector3 = ((local - b[0]).abs() - b[1]).max(Vector3.ZERO)
		best = minf(best, out.length())
	return best


## The game is never a bot, so `spectator` is the only flag it sets. `id`
## is the player's UUID (see new_uuid); one that isn't valid goes as none.
static func encode_hello(version: int, player_name: String, id: String, colour: int = NO_COLOUR, spectator := false) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.put_u8(ID_HELLO)
	b.put_u16(version)
	_put_str(b, player_name)
	b.put_u32(colour)
	b.put_u8(HELLO_SPECTATOR if spectator else 0)
	var bytes := uuid_bytes(id)
	if bytes.is_empty():
		bytes.resize(16)
	b.put_data(bytes)
	return b.data_array


## A random (version 4) UUID, lowercase and hyphenated, which is how a
## player's settings keep it.
static func new_uuid() -> String:
	var b := Crypto.new().generate_random_bytes(16)
	b[6] = b[6] & 0x0f | 0x40
	b[8] = b[8] & 0x3f | 0x80
	var hex := b.hex_encode()
	return "%s-%s-%s-%s-%s" % [hex.substr(0, 8), hex.substr(8, 4), hex.substr(12, 4), hex.substr(16, 4), hex.substr(20)]


## The 16 bytes of a hyphenated UUID, or none if `id` isn't one or is all
## zeros (which means none on the wire).
static func uuid_bytes(id: String) -> PackedByteArray:
	var hex := id.replace("-", "")
	if id.length() != 36 or hex.length() != 32 or not hex.is_valid_hex_number():
		return PackedByteArray()
	var bytes := hex.hex_decode()
	return bytes if bytes.count(0) < 16 else PackedByteArray()


## Asks to go by `player_name` from now on.
static func encode_rename(player_name: String) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.put_u8(ID_RENAME)
	_put_str(b, player_name)
	return b.data_array


## `view_tick` is the fractional server tick other players were drawn at
## (interpolation's render tick), for lag compensation. 0 or less means "now".
static func encode_input(seq: int, move: Vector2, yaw: float, pitch: float, buttons: int, view_tick: float) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.put_u8(ID_INPUT)
	b.put_u32(seq)
	b.put_float(move.x)
	b.put_float(move.y)
	b.put_float(yaw)
	b.put_float(pitch)
	b.put_u16(buttons)
	if view_tick <= 0.0:
		b.put_u32(0)
		b.put_u8(0)
	else:
		b.put_u32(int(view_tick))
		b.put_u8(int((view_tick - floorf(view_tick)) * 256.0))
	return b.data_array


## Returns a Dictionary with a "type" key set to the message ID, or an empty
## Dictionary if the packet is malformed.
static func decode_server(data: PackedByteArray) -> Dictionary:
	var n := data.size()
	if n == 0:
		return {}
	var b := StreamPeerBuffer.new()
	b.data_array = data
	var id := b.get_u8()
	var msg := {"type": id}
	match id:
		ID_WELCOME:
			if n != 8:
				return {}
			# -1 for a spectator.
			var player := b.get_u8()
			msg.player_id = -1 if player == NO_PLAYER else player
			msg.tick_rate = b.get_u16()
			msg.server_tick = b.get_u32()
		ID_REJECT:
			if n != 2:
				return {}
			msg.reason = b.get_u8()
		ID_PLAYER_JOINED:
			if n < 3:
				return {}
			msg.player_id = b.get_u8()
			var name_len := b.get_u8()
			if n != 7 + name_len:
				return {}
			msg.name = b.get_data(name_len)[1].get_string_from_utf8()
			msg.colour = b.get_u32()
		ID_PLAYER_COLOUR:
			if n != 6:
				return {}
			msg.player_id = b.get_u8()
			msg.colour = b.get_u32()
		ID_PLAYER_RENAMED:
			if n < 3:
				return {}
			msg.player_id = b.get_u8()
			var name_len := b.get_u8()
			if n != 3 + name_len:
				return {}
			msg.name = b.get_data(name_len)[1].get_string_from_utf8()
		ID_RENAME_REFUSED:
			if n != 2:
				return {}
			msg.reason = b.get_u8()
		ID_PLAYER_LEFT:
			if n != 2:
				return {}
			msg.player_id = b.get_u8()
		ID_SHOT_FIRED:
			if n != 30:
				return {}
			msg.shooter = b.get_u8()
			msg.origin = _get_vec3(b)
			msg.end = _get_vec3(b)
			var hit := b.get_u8()
			msg.hit = -1 if hit == NO_PLAYER else hit
			msg.headshot = b.get_u8() != 0
			msg.weapon = b.get_u8()
			if not WEAPONS.has(msg.weapon):
				return {}
			var vehicle := b.get_u8()
			msg.vehicle = -1 if vehicle == NO_VEHICLE else vehicle
		ID_KILLED:
			if n != 4:
				return {}
			msg.killer = b.get_u8()
			msg.victim = b.get_u8()
			msg.cause = b.get_u8()
			if msg.cause > KILL_GRENADE:
				return {}
		ID_VEHICLE_DESTROYED:
			if n != 14:
				return {}
			msg.vehicle = b.get_u8()
			msg.pos = _get_vec3(b)
		ID_ROCKET_FIRED:
			if n != 36:
				return {}
			msg.rocket = b.get_u16()
			msg.shooter = b.get_u8()
			msg.tick = b.get_u32()
			msg.origin = _get_vec3(b)
			msg.dir = _get_vec3(b)
			msg.speed = b.get_float()
		ID_ROCKET_EXPLODED:
			if n != 16:
				return {}
			msg.rocket = b.get_u16()
			msg.pos = _get_vec3(b)
			msg.hit = b.get_u8() != 0
		ID_BARREL_EXPLODED:
			if n != 14:
				return {}
			msg.barrel = b.get_u8()
			msg.pos = _get_vec3(b)
		ID_GRENADE_EXPLODED:
			if n != 16:
				return {}
			msg.grenade = b.get_u16()
			msg.pos = _get_vec3(b)
			msg.hit = b.get_u8() != 0
		ID_BOT_SKILL:
			if n != 2:
				return {}
			msg.skill = b.get_u8()
		ID_OBJECTIVE:
			if n != 4:
				return {}
			msg.kind = b.get_u8()
			var who := b.get_u8()
			msg.who = -1 if who == NO_PLAYER else who
			msg.index = b.get_u8()
			if msg.kind > OBJ_TURKEY or (msg.who < 0 and msg.kind != OBJ_FLAG_RETURNED and msg.kind != OBJ_TURKEY):
				return {}
			if msg.kind == OBJ_POINT_CAPTURED and msg.who >= TEAMS.size():
				return {}
		ID_MAP_DATA:
			var map_name = _get_str(b)
			var mode = _get_str(b)
			if map_name == null or mode == null or b.get_available_bytes() < 8:
				return {}
			msg.name = map_name
			msg.mode = mode
			msg.hash = b.get_u32()
			var text_len := b.get_u32()
			if b.get_available_bytes() != text_len:
				return {}
			msg.source = b.get_data(text_len)[1].get_string_from_utf8()
		ID_SPAWNED:
			if n != 18:
				return {}
			msg.player_id = b.get_u8()
			msg.pos = _get_vec3(b)
			msg.yaw = b.get_float()
		ID_SCOREBOARD:
			if n < 2:
				return {}
			var rows := b.get_u8()
			if n < 3 + rows * 10:
				return {}
			msg.rows = []
			for i in rows:
				var row := {}
				row.player_id = b.get_u8()
				row.score = b.get_16()
				row.kills = b.get_u16()
				row.deaths = b.get_u16()
				row.rating = b.get_u16()
				row.team = _get_team(b)
				msg.rows.append(row)
			var teams := b.get_u8()
			if teams > TEAMS.size() or n != 3 + rows * 10 + teams * 2:
				return {}
			msg.teams = []
			for i in teams:
				msg.teams.append(b.get_16())
		ID_MATCH_STATE:
			if n != 10:
				return {}
			msg.phase = b.get_u8()
			msg.ends_at_tick = b.get_u32()
			msg.score_limit = b.get_16()
			var winner := b.get_u8()
			msg.winner = -1 if winner == NO_PLAYER else winner
			msg.winning_team = _get_team(b)
		ID_PICKUPS:
			if n < 4:
				return {}
			var count := b.get_u8()
			if n < 4 + count:
				return {}
			msg.weapons = []
			for i in count:
				var w := b.get_u8()
				if w != WEAPON_NONE and not WEAPONS.has(w):
					return {}
				msg.weapons.append(w)
			var packs := b.get_u8()
			if n < 4 + count + packs:
				return {}
			msg.health = []
			for i in packs:
				var there := b.get_u8()
				if there > 1:
					return {}
				msg.health.append(there == 1)
			var barrels := b.get_u8()
			if n != 4 + count + packs + barrels:
				return {}
			msg.barrels = []
			for i in barrels:
				var there := b.get_u8()
				if there > 1:
					return {}
				msg.barrels.append(there == 1)
		ID_SNAPSHOT:
			if n < SNAPSHOT_HEADER_BYTES:
				return {}
			msg.tick = b.get_u32()
			msg.last_input_seq = b.get_u32()
			var count := b.get_u8()
			var players_end := SNAPSHOT_HEADER_BYTES + count * SNAPSHOT_ENTITY_BYTES
			if n < players_end + 1:
				return {}
			var entities := []
			for i in count:
				var e := {}
				e.player_id = b.get_u8()
				e.pos = _get_vec3(b)
				e.vel_y = b.get_float()
				e.yaw = b.get_float()
				e.pitch = b.get_float()
				e.health = b.get_u8()
				var flags := b.get_u8()
				e.alive = flags & FLAG_ALIVE != 0
				e.active_slot = 1 if flags & FLAG_SECOND_SLOT else 0
				e.sprinting = flags & FLAG_SPRINTING != 0
				e.crouched = flags & FLAG_CROUCHED != 0
				e.frozen = flags & FLAG_FROZEN != 0
				e.zoomed = flags & FLAG_ZOOMED != 0
				e.weapons = [b.get_u8(), b.get_u8()]
				e.cooldowns = [b.get_u8(), b.get_u8()]
				e.spray = b.get_u8()
				e.clip = [b.get_u8(), b.get_u8()]
				e.spare = [b.get_u8(), b.get_u8()]
				e.reload = b.get_u8()
				e.grenades = b.get_u8()
				for w in e.weapons:
					if w != WEAPON_NONE and not WEAPONS.has(w):
						return {}
				# The weapon in hand.
				e.weapon = e.weapons[e.active_slot]
				var vehicle := b.get_u8()
				e.vehicle = -1 if vehicle == NO_VEHICLE else vehicle
				e.seat = b.get_u8()
				entities.append(e)
			msg.entities = entities
			var vehicle_count := b.get_u8()
			var vehicles_end := players_end + 1 + vehicle_count * SNAPSHOT_VEHICLE_BYTES
			if n < vehicles_end + 2:
				return {}
			var vehicles := []
			for i in vehicle_count:
				var v := {}
				v.id = b.get_u8()
				v.kind = b.get_u8()
				if not VEHICLES.has(v.kind):
					return {}
				v.pos = _get_vec3(b)
				var x := b.get_float()
				var y := b.get_float()
				var z := b.get_float()
				v.rot = Quaternion(x, y, z, b.get_float())
				v.health = b.get_u16()
				v.colour = b.get_u32()
				var aim_yaw := b.get_float()
				v.aim = Vector2(aim_yaw, b.get_float())
				vehicles.append(v)
			msg.vehicles = vehicles
			var turkey := b.get_u8()
			msg.turkey = -1 if turkey == NO_PLAYER else turkey
			var flag_count := b.get_u8()
			var flags_end := vehicles_end + 2 + flag_count * SNAPSHOT_FLAG_BYTES
			if n < flags_end + 1:
				return {}
			msg.flags = []
			for i in flag_count:
				var carrier := b.get_u8()
				var home := b.get_u8()
				if home > 1:
					return {}
				msg.flags.append({"carrier": -1 if carrier == NO_PLAYER else carrier, "home": home == 1, "pos": _get_vec3(b)})
			var point_count := b.get_u8()
			var points_end := flags_end + 1 + point_count * SNAPSHOT_POINT_BYTES
			if n < points_end + 1:
				return {}
			msg.points = []
			for i in point_count:
				var owner := _get_team(b)
				var capturer := _get_team(b)
				if owner >= TEAMS.size() or capturer >= TEAMS.size():
					return {}
				msg.points.append({"owner": owner, "capturer": capturer, "progress": b.get_u8() / 255.0})
			var grenade_count := b.get_u8()
			if n != points_end + 1 + grenade_count * SNAPSHOT_GRENADE_BYTES:
				return {}
			msg.grenades = []
			for i in grenade_count:
				var grenade := b.get_u16()
				msg.grenades.append({"id": grenade, "pos": _get_vec3(b)})
		_:
			return {}
	return msg


## A team ID, or -1 for none.
static func _get_team(b: StreamPeerBuffer) -> int:
	var team := b.get_u8()
	return -1 if team == NO_TEAM else team


static func _get_vec3(b: StreamPeerBuffer) -> Vector3:
	var x := b.get_float()
	var y := b.get_float()
	var z := b.get_float()
	return Vector3(x, y, z)


## Reads a u8-length string, or returns null if the packet is too short.
static func _get_str(b: StreamPeerBuffer):
	if b.get_available_bytes() < 1:
		return null
	var str_len := b.get_u8()
	if b.get_available_bytes() < str_len:
		return null
	return b.get_data(str_len)[1].get_string_from_utf8()


static func _put_str(b: StreamPeerBuffer, s: String) -> void:
	var bytes := s.to_utf8_buffer()
	if bytes.size() > 255:
		bytes = bytes.slice(0, 255)
	b.put_u8(bytes.size())
	b.put_data(bytes)
