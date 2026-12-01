## Movement and weapon rules from PROTOCOL.md, mirrored from `step_player`
## in server/src/sim.rs. Client prediction runs it, so any drift from the
## server shows up as corrections. Keep the two in sync. Interacting isn't
## here: the server decides who picks up what and who gets in or out of a
## vehicle, and snapshots bring the result. Nor is driving: only the server
## simulates vehicles.

const P := preload("res://net/protocol.gd")
const DT := 1.0 / P.TICK_RATE


class State:
	var pos := Vector3.ZERO
	var vel_y := 0.0
	var alive := true
	## Weapon IDs in the two slots (P.WEAPON_NONE if empty), the slot in
	## hand, and per slot the inputs until that weapon can fire again.
	var weapons: Array[int] = [P.WEAPON_NONE, P.WEAPON_NONE]
	var active_slot := 0
	var cooldowns: Array[int] = [0, 0]
	## Buttons held on the previous input, to tell presses from holds.
	var prev_buttons := 0
	## As the last input left them (see stance()).
	var sprinting := false
	var crouched := false
	## The vehicle they're in, or -1 on foot.
	var vehicle := -1

	func copy() -> State:
		var s := State.new()
		s.pos = pos
		s.vel_y = vel_y
		s.alive = alive
		s.weapons = weapons.duplicate()
		s.active_slot = active_slot
		s.cooldowns = cooldowns.duplicate()
		s.prev_buttons = prev_buttons
		s.sprinting = sprinting
		s.crouched = crouched
		s.vehicle = vehicle
		return s

	## The weapon in hand, or P.WEAPON_NONE.
	func weapon() -> int:
		return weapons[active_slot]


## Runs one input. Returns the weapon it fired, or P.WEAPON_NONE.
static func step(s: State, move: Vector2, yaw: float, buttons: int, map) -> int:
	for i in 2:
		s.cooldowns[i] = maxi(s.cooldowns[i] - 1, 0)
	var pressed := buttons & ~s.prev_buttons
	s.prev_buttons = buttons
	var on_foot := s.alive and s.vehicle < 0
	var now := stance(buttons, move.y) if on_foot else [false, false]
	s.sprinting = now[0]
	s.crouched = now[1]
	# Inside a vehicle nobody walks or shoots.
	if not on_foot:
		return P.WEAPON_NONE
	# Standing on something, or just bumped a ceiling, after the last input.
	var resting := s.vel_y == 0.0
	if move.length() > 1.0:
		move = move.normalized()
	var sn := sin(yaw)
	var cs := cos(yaw)
	var speed := P.MOVE_SPEED
	if s.sprinting:
		speed = P.SPRINT_SPEED
	elif s.crouched:
		speed = P.CROUCH_SPEED
	var stride := speed * DT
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

	var other := 1 - s.active_slot
	if pressed & P.BTN_SWAP and s.weapons[other] != P.WEAPON_NONE:
		s.active_slot = other
	var weapon := s.weapon()
	# Sprinting, the gun is put away.
	if weapon == P.WEAPON_NONE or s.sprinting:
		return P.WEAPON_NONE
	var stats: Dictionary = P.WEAPONS[weapon]
	var trigger := buttons if stats.automatic else pressed
	if trigger & P.BTN_FIRE and s.cooldowns[s.active_slot] == 0:
		s.cooldowns[s.active_slot] = stats.fire_interval
		return weapon
	return P.WEAPON_NONE


## [sprinting, crouched] for an input with `buttons` held, moving `move_y`
## forward, on foot. Crouching wins over sprinting, and only running
## forward is sprinting.
static func stance(buttons: int, move_y: float) -> Array:
	var crouched := buttons & P.BTN_CROUCH != 0
	return [buttons & P.BTN_SPRINT != 0 and not crouched and move_y > 0.0, crouched]


## How far above their feet a player's eye is.
static func eye_height(crouched: bool) -> float:
	return P.EYE_HEIGHT - P.CROUCH_DROP if crouched else P.EYE_HEIGHT


## Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
static func aim_dir(yaw: float, pitch: float) -> Vector3:
	return Vector3(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch))
