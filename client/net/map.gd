extends RefCounted
## Map data and collision, mirrored from server/src/map.rs. The server sends
## the map text in MapData; prediction uses `sweep_axis` and `on_ground`, so
## they must make the same decisions as the Rust versions.

const P := preload("res://net/protocol.gd")
const MAGIC := "lan-fps-map 1"
## Slack for touching surfaces. Same value as COLLISION_EPS in map.rs.
const COLLISION_EPS := 1e-4

var name := ""
## Play area on X and Z: (min_x, min_z, max_x, max_z). The floor is y = 0.
var bounds := Vector4.ZERO
var box_min := PackedVector3Array()
var box_max := PackedVector3Array()
var spawns: Array[Dictionary] = []  # {pos: Vector3, yaw: float}
## Empty if the text parsed.
var error := ""


## Parses map text. Check `error` on the result. This trusts the server to
## have validated spawns, so it only checks what collision depends on.
static func parse(text: String):
	var m = load("res://net/map.gd").new()
	var lines := text.split("\n")
	var saw_magic := false
	for i in lines.size():
		var line := lines[i].get_slice("#", 0).strip_edges()
		if line.is_empty():
			continue
		if not saw_magic:
			if line != MAGIC:
				m.error = "line %d: expected \"%s\"" % [i + 1, MAGIC]
				return m
			saw_magic = true
			continue
		var words := line.split(" ", false)
		var nums := []
		if words[0] != "name":
			for w in words.slice(1):
				if not w.is_valid_float():
					m.error = "line %d: bad number %s" % [i + 1, w]
					return m
				nums.append(w.to_float())
		match words[0]:
			"name":
				m.name = words[1] if words.size() == 2 else ""
			"bounds":
				if nums.size() != 4:
					m.error = "line %d: bounds takes 4 numbers" % (i + 1)
					return m
				m.bounds = Vector4(nums[0], nums[1], nums[2], nums[3])
			"box":
				if nums.size() != 6:
					m.error = "line %d: box takes 6 numbers" % (i + 1)
					return m
				m.box_min.append(Vector3(nums[0], nums[1], nums[2]))
				m.box_max.append(Vector3(nums[3], nums[4], nums[5]))
			"spawn":
				if nums.size() != 4:
					m.error = "line %d: spawn takes 4 numbers" % (i + 1)
					return m
				m.spawns.append({"pos": Vector3(nums[0], nums[1], nums[2]), "yaw": nums[3]})
			_:
				m.error = "line %d: unknown keyword %s" % [i + 1, words[0]]
				return m
	if not saw_magic:
		m.error = "empty map"
	elif m.name.is_empty() or m.bounds == Vector4.ZERO:
		m.error = "missing name or bounds"
	return m


func box_count() -> int:
	return box_min.size()


## Clamps a player position so their collision box stays in bounds.
func clamp_to_bounds(pos: Vector3) -> Vector3:
	var r := P.PLAYER_HALF_WIDTH
	pos.x = clampf(pos.x, bounds.x + r, bounds.z - r)
	pos.z = clampf(pos.z, bounds.y + r, bounds.w - r)
	return pos


## Moves a player along one axis (0 = X, 1 = Y, 2 = Z), stopping at the first
## box in the way. Returns [new position, whether a box stopped it].
func sweep_axis(pos: Vector3, axis: int, delta: float) -> Array:
	var me_min := _player_min(pos)
	var me_max := _player_max(pos)
	var lo := 0.0 if axis == 1 else P.PLAYER_HALF_WIDTH
	var hi := P.PLAYER_HEIGHT if axis == 1 else P.PLAYER_HALF_WIDTH
	var target: float = pos[axis] + delta
	var blocked := false
	for i in box_min.size():
		var b_min := box_min[i]
		var b_max := box_max[i]
		if not _overlaps_except(me_min, me_max, b_min, b_max, axis):
			continue
		if delta > 0.0 and me_max[axis] <= b_min[axis] + COLLISION_EPS:
			var limit: float = b_min[axis] - hi
			if limit < target:
				target = limit
				blocked = true
		elif delta < 0.0 and me_min[axis] >= b_max[axis] - COLLISION_EPS:
			var limit: float = b_max[axis] + lo
			if limit > target:
				target = limit
				blocked = true
	pos[axis] = target
	return [pos, blocked]


## True if the player is standing on the floor or on top of a box.
func on_ground(pos: Vector3) -> bool:
	if pos.y <= COLLISION_EPS:
		return true
	var me_min := _player_min(pos)
	var me_max := _player_max(pos)
	for i in box_min.size():
		if absf(me_min.y - box_max[i].y) <= COLLISION_EPS and _overlaps_except(me_min, me_max, box_min[i], box_max[i], 1):
			return true
	return false


## Distance along a unit ray to the first box or the floor, capped at max_t.
func raycast(origin: Vector3, dir: Vector3, max_t: float) -> float:
	var best := max_t
	if dir.y < 0.0:
		best = minf(best, -origin.y / dir.y)
	for i in box_min.size():
		var t := _ray_box(origin, dir, box_min[i], box_max[i])
		if t >= 0.0:
			best = minf(best, t)
	return maxf(best, 0.0)


## FNV-1a over the text with \r removed; matches map::fnv1a on the server.
static func fnv1a(text: String) -> int:
	var h := 0x811c9dc5
	for b in text.to_utf8_buffer():
		if b == 0x0d:
			continue
		h = ((h ^ b) * 0x01000193) & 0xffffffff
	return h


static func _player_min(pos: Vector3) -> Vector3:
	return Vector3(pos.x - P.PLAYER_HALF_WIDTH, pos.y, pos.z - P.PLAYER_HALF_WIDTH)


static func _player_max(pos: Vector3) -> Vector3:
	return Vector3(pos.x + P.PLAYER_HALF_WIDTH, pos.y + P.PLAYER_HEIGHT, pos.z + P.PLAYER_HALF_WIDTH)


static func _overlaps_except(a_min: Vector3, a_max: Vector3, b_min: Vector3, b_max: Vector3, skip: int) -> bool:
	for i in 3:
		if i == skip:
			continue
		if not (a_min[i] < b_max[i] - COLLISION_EPS and a_max[i] > b_min[i] + COLLISION_EPS):
			return false
	return true


## Slab test. Returns the entry distance, or -1 if the ray misses or starts
## inside the box.
static func _ray_box(origin: Vector3, dir: Vector3, b_min: Vector3, b_max: Vector3) -> float:
	var t0 := -INF
	var t1 := INF
	for i in 3:
		if absf(dir[i]) < 1e-8:
			if origin[i] < b_min[i] or origin[i] > b_max[i]:
				return -1.0
			continue
		var a: float = (b_min[i] - origin[i]) / dir[i]
		var c: float = (b_max[i] - origin[i]) / dir[i]
		t0 = maxf(t0, minf(a, c))
		t1 = minf(t1, maxf(a, c))
	return t0 if t0 <= t1 and t0 >= 0.0 else -1.0
