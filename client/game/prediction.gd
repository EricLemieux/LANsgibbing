extends RefCounted
## Client-side prediction for the local player. Each sent input is applied
## right away and kept until the server acks it. When a snapshot arrives, the
## state restarts from the server's copy and the unacked inputs are replayed
## on top of it.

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
## metres. Zero while the GDScript and Rust movement code agree.
var last_error := 0.0
var max_error := 0.0
var mispredictions := 0
## The current map (net/map.gd). Set before the first apply().
var map

var _pending: Array[Dictionary] = []


func reset(pos: Vector3, alive: bool) -> void:
	state = Movement.State.new()
	state.pos = pos
	state.alive = alive
	prev_state = state.copy()
	_pending.clear()


func apply(seq: int, move: Vector2, yaw: float, buttons: int) -> void:
	prev_state = state.copy()
	Movement.step(state, move, yaw, buttons, map)
	_pending.append({"seq": seq, "move": move, "yaw": yaw, "buttons": buttons, "pos": state.pos})
	if _pending.size() > MAX_PENDING:
		_pending.pop_front()


func reconcile(server_pos: Vector3, server_vel_y: float, alive: bool, ack: int) -> void:
	while not _pending.is_empty() and _pending[0].seq <= ack:
		var done: Dictionary = _pending.pop_front()
		if done.seq == ack:
			last_error = server_pos.distance_to(done.pos)
			max_error = maxf(max_error, last_error)
			if last_error > 0.001:
				mispredictions += 1

	var s := Movement.State.new()
	s.pos = server_pos
	s.vel_y = server_vel_y
	s.alive = alive
	for input in _pending:
		Movement.step(s, input.move, input.yaw, input.buttons, map)
		input.pos = s.pos
	# Shift the previous frame by the same correction so the render lerp
	# doesn't stretch across it.
	prev_state.pos += s.pos - state.pos
	prev_state.alive = s.alive
	state = s


func render_pos() -> Vector3:
	return prev_state.pos.lerp(state.pos, Engine.get_physics_interpolation_fraction())
