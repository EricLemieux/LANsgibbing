extends RefCounted
## Buffers snapshots and samples remote players and vehicles a little in the
## past, so they move smoothly between 64 Hz updates instead of stepping.

const P := preload("res://net/protocol.gd")
## How far behind the newest snapshot to render, in ticks (~31 ms).
const DELAY_TICKS := 2.0
const MAX_SNAPSHOTS := 32
## A jump this large between two snapshots is a respawn, not movement.
const TELEPORT_DISTANCE := 3.0
## Fraction of the clock error corrected per snapshot.
const CLOCK_GAIN := 0.1

## Fractional server tick being rendered, or -1 before the first snapshot.
var render_tick := -1.0
var _snaps: Array[Dictionary] = []  # {tick, players: {id: entity}, vehicles: {id: vehicle}}, oldest first
## The newest snapshot at or before `render_tick` and the one after it, or
## empty. Every sample between two changes of `render_tick` shares them, so
## _find_pair finds them once instead of each sample scanning `_snaps`.
var _before: Dictionary = {}
var _after: Dictionary = {}


func clear() -> void:
	render_tick = -1.0
	_snaps.clear()
	_before = {}
	_after = {}


func push(tick: int, entities: Array, vehicle_list: Array = []) -> void:
	if not _snaps.is_empty() and tick <= _snaps[-1].tick:
		return
	var players := {}
	for e in entities:
		players[e.player_id] = e
	var vehicles := {}
	for v in vehicle_list:
		vehicles[v.id] = v
	_snaps.append({"tick": tick, "players": players, "vehicles": vehicles})
	if _snaps.size() > MAX_SNAPSHOTS:
		_snaps.pop_front()

	var target := tick - DELAY_TICKS
	if render_tick < 0.0 or absf(render_tick - target) > DELAY_TICKS * 2.0:
		render_tick = target
	else:
		render_tick += (target - render_tick) * CLOCK_GAIN
	_find_pair()


func advance(delta: float) -> void:
	if render_tick < 0.0:
		return
	render_tick = minf(render_tick + delta * P.TICK_RATE, _snaps[-1].tick)
	_find_pair()


## Returns {pos, yaw, pitch, alive, health, weapon, vehicle, sprinting,
## crouched, zoomed, reload, grenades} for a player at `render_tick`, or an empty Dictionary if no
## buffered snapshot has them. `weapon` is the one in hand.
func sample(player_id: int) -> Dictionary:
	var around := _around("players", player_id)
	if around.size() < 4:
		return around[0] if not around.is_empty() else {}
	var before: Dictionary = around[0]
	var after: Dictionary = around[1]
	var t: float = around[2]
	return {
		"pos": before.pos.lerp(after.pos, t),
		"yaw": lerp_angle(before.yaw, after.yaw, t),
		"pitch": lerpf(before.pitch, after.pitch, t),
		"alive": before.alive if t < 0.5 else after.alive,
		"health": before.health if t < 0.5 else after.health,
		"weapon": before.weapon if t < 0.5 else after.weapon,
		"vehicle": before.vehicle if t < 0.5 else after.vehicle,
		"sprinting": before.sprinting if t < 0.5 else after.sprinting,
		"crouched": before.crouched if t < 0.5 else after.crouched,
		"zoomed": before.zoomed if t < 0.5 else after.zoomed,
		"reload": before.reload if t < 0.5 else after.reload,
		"grenades": before.grenades if t < 0.5 else after.grenades,
	}


## Returns {pos, rot, health, colour, kind, vel, aim} for a vehicle at
## `render_tick`, or an empty Dictionary if no buffered snapshot has it.
## `vel` is its velocity between the snapshots around that time.
func sample_vehicle(id: int) -> Dictionary:
	var around := _around("vehicles", id)
	if around.size() < 4:
		if around.is_empty():
			return {}
		var only: Dictionary = around[0].duplicate()
		only.vel = Vector3.ZERO
		return only
	var before: Dictionary = around[0]
	var after: Dictionary = around[1]
	var t: float = around[2]
	return {
		"pos": before.pos.lerp(after.pos, t),
		"rot": before.rot.slerp(after.rot, t),
		"health": before.health if t < 0.5 else after.health,
		"colour": before.colour if t < 0.5 else after.colour,
		"kind": before.kind,
		"vel": (after.pos - before.pos) / float(around[3]) * P.TICK_RATE,
		# The turret turns the short way round.
		"aim": Vector2(lerp_angle(before.aim.x, after.aim.x, t), lerpf(before.aim.y, after.aim.y, t)),
	}


## The newest vehicles snapshot, by ID, or an empty Dictionary.
func latest_vehicles() -> Dictionary:
	return {} if _snaps.is_empty() else _snaps[-1].vehicles


## Finds the snapshots on either side of `render_tick`, from the newest end,
## since `render_tick` is only DELAY_TICKS behind it. Leaves both empty when
## `render_tick` is before every snapshot.
func _find_pair() -> void:
	_before = {}
	_after = {}
	for i in range(_snaps.size() - 1, -1, -1):
		if _snaps[i].tick <= render_tick:
			_before = _snaps[i]
			if i + 1 < _snaps.size():
				_after = _snaps[i + 1]
			return


## Finds the snapshots of an entity (`group` "players" or "vehicles") on
## either side of `render_tick`. Returns [before, after, fraction between,
## ticks between] to interpolate, or [the one to show as is] when there's
## nothing to interpolate with or it jumped too far (a respawn), or [] when
## no snapshot has it. Uses the pair from _find_pair when the entity is in
## both, and scans every snapshot only when it isn't (it just joined, died
## or blew up).
func _around(group: String, id: int) -> Array:
	if not _before.is_empty() and _before[group].has(id):
		if _after.is_empty():
			return [_before[group][id]]
		if _after[group].has(id):
			return _between(_before[group][id], _after[group][id], _before.tick, _after.tick)
	var before: Dictionary = {}
	var after: Dictionary = {}
	var before_tick := 0.0
	var after_tick := 0.0
	for snap in _snaps:
		if not snap[group].has(id):
			continue
		if snap.tick <= render_tick:
			before = snap[group][id]
			before_tick = snap.tick
		else:
			after = snap[group][id]
			after_tick = snap.tick
			break
	if before.is_empty():
		return [] if after.is_empty() else [after]
	if after.is_empty():
		return [before]
	return _between(before, after, before_tick, after_tick)


## _around's answer for an entity in snapshots at `before_tick` and
## `after_tick`.
func _between(before: Dictionary, after: Dictionary, before_tick: float, after_tick: float) -> Array:
	if before.pos.distance_to(after.pos) > TELEPORT_DISTANCE:
		return [before]
	return [before, after, (render_tick - before_tick) / (after_tick - before_tick), after_tick - before_tick]
