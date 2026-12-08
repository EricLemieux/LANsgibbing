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
	## Shots fired since fire was last let go, for the weapon's spray.
	var spray := 0
	## Per slot, rounds in the clip and spare rounds, and the inputs until
	## the weapon in hand finishes reloading (0 when it isn't).
	var clip: Array[int] = [0, 0]
	var spare: Array[int] = [0, 0]
	var reload := 0
	## Grenades carried.
	var grenades := 0
	## Buttons held on the previous input, to tell presses from holds.
	var prev_buttons := 0
	## As the last input left them (see stance()).
	var sprinting := false
	var crouched := false
	var zoomed := false
	## The vehicle they're in, or -1 on foot.
	var vehicle := -1
	## During a round's countdown: inputs only turn and look.
	var frozen := false

	func copy() -> State:
		var s := State.new()
		s.pos = pos
		s.vel_y = vel_y
		s.alive = alive
		s.weapons = weapons.duplicate()
		s.active_slot = active_slot
		s.cooldowns = cooldowns.duplicate()
		s.spray = spray
		s.clip = clip.duplicate()
		s.spare = spare.duplicate()
		s.reload = reload
		s.grenades = grenades
		s.prev_buttons = prev_buttons
		s.sprinting = sprinting
		s.crouched = crouched
		s.zoomed = zoomed
		s.vehicle = vehicle
		s.frozen = frozen
		return s

	## The weapon in hand, or P.WEAPON_NONE.
	func weapon() -> int:
		return weapons[active_slot]


## Runs one input. Returns the weapon it fired, or P.WEAPON_NONE.
static func step(s: State, move: Vector2, yaw: float, buttons: int, map) -> int:
	# Frozen, nothing else changes, not even the buttons a press is told by.
	if s.frozen:
		return P.WEAPON_NONE
	for i in 2:
		s.cooldowns[i] = maxi(s.cooldowns[i] - 1, 0)
	var pressed := buttons & ~s.prev_buttons
	s.prev_buttons = buttons
	# Inside a vehicle nobody walks or shoots.
	if not s.alive or s.vehicle >= 0:
		s.sprinting = false
		s.crouched = false
		s.zoomed = false
		s.spray = 0
		s.reload = 0
		return P.WEAPON_NONE
	# Standing on something, or just bumped a ceiling, after the last input.
	var resting := s.vel_y == 0.0
	_crouch(s, buttons & P.BTN_CROUCH != 0, resting, map)
	s.sprinting = sprinting(buttons, move.y, s.crouched)
	s.zoomed = buttons & P.BTN_ZOOM != 0
	if move.length() > 1.0:
		move = move.normalized()
	var sn := sin(yaw)
	var cs := cos(yaw)
	# Crouching slows a player down on the ground, not in the air.
	var speed := P.MOVE_SPEED
	if s.sprinting:
		speed = P.SPRINT_SPEED
	elif s.crouched and resting:
		speed = P.CROUCH_SPEED
	elif s.zoomed:
		speed = P.ZOOM_SPEED
	var stride := speed * DT
	# right = (cos, 0, -sin), forward = (-sin, 0, -cos)
	s.pos = map.walk_axis(s.pos, 0, (cs * move.x - sn * move.y) * stride, resting, s.crouched)
	s.pos = map.walk_axis(s.pos, 2, (-sn * move.x - cs * move.y) * stride, resting, s.crouched)
	s.pos = map.clamp_to_bounds(s.pos)

	var jumped: bool = buttons & P.BTN_JUMP and map.on_ground(s.pos, s.crouched)
	if jumped:
		s.vel_y = P.JUMP_SPEED
	s.vel_y -= P.GRAVITY * DT
	var swept: Array = map.sweep_axis(s.pos, 1, s.vel_y * DT, s.crouched)
	s.pos = swept[0]
	# Landing on a box, or bumping your head on one.
	if swept[1]:
		s.vel_y = 0.0
	if s.pos.y <= 0.0:
		s.pos.y = 0.0
		s.vel_y = 0.0
	elif resting and not jumped and not swept[1]:
		# Walked down a slope or off a step: stay on the ground.
		var snapped = map.snap_down(s.pos, s.crouched)
		if snapped != null:
			s.pos = snapped
			s.vel_y = 0.0

	var other := 1 - s.active_slot
	if pressed & P.BTN_SWAP and s.weapons[other] != P.WEAPON_NONE:
		s.active_slot = other
		s.spray = 0
		s.reload = 0
	if buttons & P.BTN_FIRE == 0 or s.sprinting:
		s.spray = 0
	# Grenades have their own button, whatever is in hand. The server
	# throws after the weapon in hand has had its go, but neither touches
	# what the other needs, so the order makes no difference.
	if pressed & P.BTN_THROW and s.grenades > 0 and not s.sprinting:
		s.grenades -= 1
	return _fire(s, buttons, pressed)


## The weapon in hand's part of step(): reloading and firing. Returns the
## weapon it fired, or P.WEAPON_NONE.
static func _fire(s: State, buttons: int, pressed: int) -> int:
	var weapon := s.weapon()
	if weapon == P.WEAPON_NONE:
		return P.WEAPON_NONE
	var slot := s.active_slot
	var stats: Dictionary = P.WEAPONS[weapon]
	if s.reload > 0:
		s.reload -= 1
		if s.reload == 0:
			var rounds := mini(stats.clip - s.clip[slot], s.spare[slot])
			s.clip[slot] += rounds
			s.spare[slot] -= rounds
	var reloadable: bool = s.reload == 0 and s.clip[slot] < stats.clip and s.spare[slot] > 0
	if pressed & P.BTN_RELOAD and reloadable:
		s.reload = stats.reload
	var trigger := buttons if stats.automatic else pressed
	# Sprinting, the gun is put away.
	if not trigger & P.BTN_FIRE or s.cooldowns[slot] != 0 or s.reload != 0 or s.sprinting:
		return P.WEAPON_NONE
	if s.clip[slot] == 0:
		# An empty clip reloads instead.
		if reloadable:
			s.reload = stats.reload
		return P.WEAPON_NONE
	s.clip[slot] -= 1
	s.cooldowns[slot] = stats.fire_interval
	s.spray += 1
	# The last round reloads by itself.
	if s.clip[slot] == 0 and s.spare[slot] > 0:
		s.reload = stats.reload
	return weapon


## Whether an input with `buttons` held, moving `move_y` forward, has a
## player on foot sprinting, given whether it left them crouched. Only
## running forward standing up, not zoomed, is sprinting.
static func sprinting(buttons: int, move_y: float, crouched: bool) -> bool:
	return buttons & P.BTN_SPRINT != 0 and buttons & P.BTN_ZOOM == 0 and not crouched and move_y > 0.0


## Crouching and standing up, at the start of an input, if they `want` to
## be crouched. Crouching always works: on the ground (`resting`) it lowers
## their top, in the air it pulls their feet up CROUCH_DROP. Standing up
## needs room: in the air the feet go back down if they can, or else the
## top goes up; on the ground the top goes up. Mirrors crouch() in sim.rs.
static func _crouch(s: State, want: bool, resting: bool, map) -> void:
	if want and not s.crouched:
		s.crouched = true
		if not resting:
			s.pos.y += P.CROUCH_DROP
	elif not want and s.crouched:
		var tries: Array[Vector3] = [s.pos]
		if not resting:
			tries.push_front(Vector3(s.pos.x, s.pos.y - P.CROUCH_DROP, s.pos.z))
		for p in tries:
			if map.player_fits(p):
				s.pos = p
				s.crouched = false
				return


## How far above their feet a player's eye is.
static func eye_height(crouched: bool) -> float:
	return P.EYE_HEIGHT - P.CROUCH_DROP if crouched else P.EYE_HEIGHT


## Radians a shot climbs above the player's pitch: the spray of the shot
## that just left `s` with its `spray` count.
static func spray_pitch(s: State) -> float:
	var weapon := s.weapon()
	if weapon == P.WEAPON_NONE or s.spray == 0:
		return 0.0
	return mini(s.spray - 1, P.SPRAY_SHOTS) * P.WEAPONS[weapon].spray


## How far a shot fired from the hip on input `seq` strays from the aim, as
## radians of yaw (x) and pitch (y), up to `spread` away; see sim.rs
## hip_spread. Only drawn, so it needn't match the server to the bit.
static func hip_spread(seq: int, spread: float) -> Vector2:
	var h := seq & 0xffffffff
	h ^= h >> 16
	h = (h * 0x7feb352d) & 0xffffffff
	h ^= h >> 15
	h = (h * 0x846ca68b) & 0xffffffff
	h ^= h >> 16
	var angle := (h & 0xffff) / 65536.0 * TAU
	var r := sqrt((h >> 16) / 65536.0) * spread
	return Vector2(r * cos(angle), r * sin(angle))


## Where pellet `i` of a shot with `pellets` pellets goes, as radians of yaw
## (x) and pitch (y) off the aim: the first down the middle, the rest in a
## ring, every other one `spread` out and the ones between half that; see
## sim.rs pellet_offset.
static func pellet_offset(i: int, pellets: int, spread: float) -> Vector2:
	if i == 0:
		return Vector2.ZERO
	var angle := float(i - 1) / (pellets - 1) * TAU
	var r := spread if i % 2 == 1 else spread / 2.0
	return Vector2(r * cos(angle), r * sin(angle))


## Unit view vector. yaw 0 / pitch 0 looks down -Z; positive pitch looks up.
static func aim_dir(yaw: float, pitch: float) -> Vector3:
	return Vector3(-sin(yaw) * cos(pitch), sin(pitch), -cos(yaw) * cos(pitch))
