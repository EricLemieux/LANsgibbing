extends RefCounted
## Buffers snapshots and samples remote players a little in the past, so
## they move smoothly between 30 Hz updates instead of stepping.

const P := preload("res://net/protocol.gd")
## How far behind the newest snapshot to render, in ticks (~67 ms).
const DELAY_TICKS := 2.0
const MAX_SNAPSHOTS := 32
## A jump this large between two snapshots is a respawn, not movement.
const TELEPORT_DISTANCE := 3.0
## Fraction of the clock error corrected per snapshot.
const CLOCK_GAIN := 0.1

## Fractional server tick being rendered, or -1 before the first snapshot.
var render_tick := -1.0
var _snaps: Array[Dictionary] = []  # {tick, players: {id: entity}}, oldest first


func clear() -> void:
	render_tick = -1.0
	_snaps.clear()


func push(tick: int, entities: Array) -> void:
	if not _snaps.is_empty() and tick <= _snaps[-1].tick:
		return
	var players := {}
	for e in entities:
		players[e.player_id] = e
	_snaps.append({"tick": tick, "players": players})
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


## Returns {pos, yaw, pitch, alive, health, weapon} for a player at
## `render_tick`, or an empty Dictionary if no buffered snapshot has them.
## `weapon` is the one in hand.
func sample(player_id: int) -> Dictionary:
	var before: Dictionary = {}
	var after: Dictionary = {}
	var before_tick := 0.0
	var after_tick := 0.0
	for snap in _snaps:
		if not snap.players.has(player_id):
			continue
		if snap.tick <= render_tick:
			before = snap.players[player_id]
			before_tick = snap.tick
		else:
			after = snap.players[player_id]
			after_tick = snap.tick
			break
	if before.is_empty():
		return after
	if after.is_empty() or before.pos.distance_to(after.pos) > TELEPORT_DISTANCE:
		return before
	var t := (render_tick - before_tick) / (after_tick - before_tick)
	return {
		"pos": before.pos.lerp(after.pos, t),
		"yaw": lerp_angle(before.yaw, after.yaw, t),
		"pitch": lerpf(before.pitch, after.pitch, t),
		"alive": before.alive if t < 0.5 else after.alive,
		"health": before.health if t < 0.5 else after.health,
		"weapon": before.weapon if t < 0.5 else after.weapon,
	}
