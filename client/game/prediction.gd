extends RefCounted
## Client-side prediction for the local player. Each sent input is applied
## right away and kept until the server acks it. When a snapshot arrives, the
## state restarts from the server's copy and the unacked inputs are replayed
## on top of it. Weapons are predicted the same way, so swaps and shots
## happen as you press, but pickups wait for the server. So does getting
## into or out of a vehicle, and a player inside one isn't predicted at all:
## the vehicle's snapshots place them.

const Movement := preload("res://net/movement.gd")
## Inputs normally clear within a round trip. This only bounds memory if the
## server stops acking.
const MAX_PENDING := 128

## Predicted state after every input sent so far.
var state := Movement.State.new()
## State one tick earlier. Rendering lerps from it to `state` using the
## physics interpolation fraction.
var prev_state := Movement.State.new()
## How far the prediction for the newest acked input was from the server, in
## metres. Zero while the GDScript and Rust movement code agree. Inputs where
## either side had the player dead, in a vehicle or frozen don't count.
var last_error := 0.0
var max_error := 0.0
var mispredictions := 0
## The current map (net/map.gd). Set before the first apply().
var map

var _pending: Array[Dictionary] = []
## Buttons of the newest acked input. The server tells presses from holds
## by the last input it simulated, which is that one.
var _acked_buttons := 0


## Starts over from a snapshot entity (see protocol.gd), dropping any
## unacked inputs.
func reset(e: Dictionary) -> void:
	state = _from_snapshot(e)
	prev_state = state.copy()
	_pending.clear()
	_acked_buttons = 0


## Applies one input as it's sent. Returns the weapon it fired, or
## P.WEAPON_NONE.
func apply(seq: int, move: Vector2, yaw: float, buttons: int) -> int:
	prev_state = state.copy()
	var fired := Movement.step(state, move, yaw, buttons, map)
	_pending.append({"seq": seq, "move": move, "yaw": yaw, "buttons": buttons, "pos": state.pos, "walking": _walking(state)})
	if _pending.size() > MAX_PENDING:
		_pending.pop_front()
	return fired


func reconcile(e: Dictionary, ack: int) -> void:
	while not _pending.is_empty() and _pending[0].seq <= ack:
		var done: Dictionary = _pending.pop_front()
		if done.seq == ack:
			_acked_buttons = done.buttons
			# Respawning, and getting in or out, move the player in ways we
			# don't predict. The server respawns before running the input.
			if done.walking and e.alive and e.vehicle < 0 and not e.frozen:
				last_error = e.pos.distance_to(done.pos)
				max_error = maxf(max_error, last_error)
				if last_error > 0.001:
					mispredictions += 1

	var s := _from_snapshot(e)
	s.prev_buttons = _acked_buttons
	for input in _pending:
		Movement.step(s, input.move, input.yaw, input.buttons, map)
		input.pos = s.pos
		input.walking = _walking(s)
	# Shift the previous frame by the same correction so the render lerp
	# doesn't stretch across it.
	prev_state.pos += s.pos - state.pos
	prev_state.alive = s.alive
	if s.crouched != state.crouched:
		prev_state.crouched = s.crouched
	state = s


func render_pos() -> Vector3:
	return prev_state.pos.lerp(state.pos, Engine.get_physics_interpolation_fraction())


## Our eye, lerped the same way. Crouching in the air raises the feet as
## far as it lowers the eye above them, so the eye doesn't move.
func render_eye() -> Vector3:
	var before := prev_state.pos + Vector3.UP * Movement.eye_height(prev_state.crouched)
	var after := state.pos + Vector3.UP * Movement.eye_height(state.crouched)
	return before.lerp(after, Engine.get_physics_interpolation_fraction())


static func _walking(s: Movement.State) -> bool:
	return s.alive and s.vehicle < 0 and not s.frozen


static func _from_snapshot(e: Dictionary) -> Movement.State:
	var s := Movement.State.new()
	s.pos = e.pos
	s.vel_y = e.vel_y
	s.alive = e.alive
	s.sprinting = e.sprinting
	s.crouched = e.crouched
	s.zoomed = e.zoomed
	s.weapons.assign(e.weapons)
	s.active_slot = e.active_slot
	s.cooldowns.assign(e.cooldowns)
	s.spray = e.spray
	s.clip.assign(e.clip)
	s.spare.assign(e.spare)
	s.reload = e.reload
	s.grenades = e.grenades
	s.vehicle = e.vehicle
	s.frozen = e.frozen
	return s
