## Movement rule from PROTOCOL.md, mirrored from `step_player` in
## server/src/sim.rs. Client prediction runs it, so any drift from the
## server shows up as corrections. Keep the two in sync.

const P := preload("res://net/protocol.gd")
const DT := 1.0 / P.TICK_RATE


class State:
	var pos := Vector3.ZERO
	var vel_y := 0.0
	var alive := true

	func copy() -> State:
		var s := State.new()
		s.pos = pos
		s.vel_y = vel_y
		s.alive = alive
		return s


static func step(s: State, move: Vector2, yaw: float, buttons: int) -> void:
	if not s.alive:
		return
	if move.length() > 1.0:
		move = move.normalized()
	var sn := sin(yaw)
	var cs := cos(yaw)
	var stride := P.MOVE_SPEED * DT
	# right = (cos, 0, -sin), forward = (-sin, 0, -cos)
	s.pos.x = clampf(s.pos.x + (cs * move.x - sn * move.y) * stride, -P.ARENA_HALF_SIZE, P.ARENA_HALF_SIZE)
	s.pos.z = clampf(s.pos.z + (-sn * move.x - cs * move.y) * stride, -P.ARENA_HALF_SIZE, P.ARENA_HALF_SIZE)

	if s.pos.y <= 0.0 and buttons & P.BTN_JUMP:
		s.vel_y = P.JUMP_SPEED
	s.vel_y -= P.GRAVITY * DT
	s.pos.y += s.vel_y * DT
	if s.pos.y <= 0.0:
		s.pos.y = 0.0
		s.vel_y = 0.0


## Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
static func aim_dir(yaw: float, pitch: float) -> Vector3:
	return Vector3(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch))
