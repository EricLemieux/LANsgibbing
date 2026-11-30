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


static func step(s: State, move: Vector2, yaw: float, buttons: int, map) -> void:
	if not s.alive:
		return
	# Standing on something, or just bumped a ceiling, after the last input.
	var resting := s.vel_y == 0.0
	if move.length() > 1.0:
		move = move.normalized()
	var sn := sin(yaw)
	var cs := cos(yaw)
	var stride := P.MOVE_SPEED * DT
	# right = (cos, 0, -sin), forward = (-sin, 0, -cos)
	s.pos = map.walk_axis(s.pos, 0, (cs * move.x - sn * move.y) * stride, resting)
	s.pos = map.walk_axis(s.pos, 2, (-sn * move.x - cs * move.y) * stride, resting)
	s.pos = map.clamp_to_bounds(s.pos)

	var jumped: bool = buttons & P.BTN_JUMP and map.on_ground(s.pos)
	if jumped:
		s.vel_y = P.JUMP_SPEED
	s.vel_y -= P.GRAVITY * DT
	var swept: Array = map.sweep_axis(s.pos, 1, s.vel_y * DT)
	s.pos = swept[0]
	# Landing on a box, or bumping your head on one.
	if swept[1]:
		s.vel_y = 0.0
	if s.pos.y <= 0.0:
		s.pos.y = 0.0
		s.vel_y = 0.0
	elif resting and not jumped and not swept[1]:
		# Walked down a slope or off a step: stay on the ground.
		var snapped = map.snap_down(s.pos)
		if snapped != null:
			s.pos = snapped
			s.vel_y = 0.0


## Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
static func aim_dir(yaw: float, pitch: float) -> Vector3:
	return Vector3(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch))
