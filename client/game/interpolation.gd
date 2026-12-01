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


func clear() -> void:
	render_tick = -1.0
	_snaps.clear()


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


func advance(delta: float) -> void:
	if render_tick < 0.0:
		return
	render_tick = minf(render_tick + delta * P.TICK_RATE, _snaps[-1].tick)


## Returns {pos, yaw, pitch, alive, health, weapon, vehicle, sprinting,
## crouched} for a player at `render_tick`, or an empty Dictionary if no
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


## Finds the snapshots of an entity (`group` "players" or "vehicles") on
## either side of `render_tick`. Returns [before, after, fraction between,
## ticks between] to interpolate, or [the one to show as is] when there's
## nothing to interpolate with or it jumped too far (a respawn), or [] when
## no snapshot has it.
func _around(group: String, id: int) -> Array:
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
	if after.is_empty() or before.pos.distance_to(after.pos) > TELEPORT_DISTANCE:
		return [before]
	return [before, after, (render_tick - before_tick) / (after_tick - before_tick), after_tick - before_tick]
