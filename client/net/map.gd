extends RefCounted
## Map data and collision, mirrored from server/src/map.rs. The server sends
## the map text in MapData; prediction uses `walk_axis`, `sweep_axis`,
## `snap_down`, `on_ground` and `player_fits`, so they must make the same
## decisions as the Rust versions. See map.rs for how rotated boxes and hulls
## collide, and how they collide with crouched players, whose collision box is
## CROUCH_DROP shorter. Queries test only the boxes the grid lists near them,
## as in map.rs, which gives the same answers as testing them all.

const P := preload("res://net/protocol.gd")
const MAGIC := "lansgibbing-map 1"
## Slack for touching surfaces. Same value as COLLISION_EPS in map.rs.
const COLLISION_EPS := 1e-4
## Below this two directions count as parallel. Same as PARALLEL in map.rs.
const PARALLEL := 1e-6
const AXES: Array[Vector3] = [Vector3(1, 0, 0), Vector3(0, 1, 0), Vector3(0, 0, 1)]
## A box with no colour of its own; the client draws it in the default one.
const NO_COLOUR := Color(0, 0, 0, 0)
## What _enter returns when the box isn't in the way.
const NO_HIT := Vector4(0, 0, 0, INF)
## How wide a grid cell is, in metres. Same as GRID_CELL in map.rs.
const GRID_CELL := 4.0
## Room the grid adds round each box. Same as GRID_MARGIN in map.rs.
const GRID_MARGIN := 0.01
## Hull limits and tolerance, as in map.rs.
const MAX_HULLS := 512
const MAX_HULL_VERTS := 64
const MAX_HULL_FACES := 32
const MAX_HULL_AXES := 128
const MAX_LIGHTS := 128
const MAX_LIGHT_RANGE := 50.0
const HULL_TOLERANCE := 1e-3

var name := ""
## Play area on X and Z: (min_x, min_z, max_x, max_z). The floor is y = 0.
var bounds := Vector4.ZERO
var box_min := PackedVector3Array()
var box_max := PackedVector3Array()
## Rotated boxes: centre, half size, and the box's own X, Y and Z axes (three
## entries per box).
var obb_centre := PackedVector3Array()
var obb_half := PackedVector3Array()
var obb_axes := PackedVector3Array()
## Hulls. Hull i's vertices are hull_verts[hull_vert_first[i]] up to
## hull_verts[hull_vert_first[i + 1]], and its faces are hull_face_first[i] up
## to hull_face_first[i + 1]. Face f's outward unit normal is hull_normal[f],
## its plane hull_normal[f].dot(p) = hull_d[f], and its corners, counter-
## clockwise seen from outside, are hull_verts[hull_corners[k]] for k from
## hull_corner_first[f] up to hull_corner_first[f + 1].
var hull_verts := PackedVector3Array()
var hull_vert_first := PackedInt32Array([0])
var hull_face_first := PackedInt32Array([0])
var hull_normal := PackedVector3Array()
var hull_d := PackedFloat32Array()
var hull_corners := PackedInt32Array()
var hull_corner_first := PackedInt32Array([0])
## Each box's colour from its `colour RRGGBB`, or NO_COLOUR (box_colour for
## axis-aligned boxes, obb_colour for rotated ones, hull_colour for hulls, in
## the same order).
var box_colour := PackedColorArray()
var obb_colour := PackedColorArray()
var hull_colour := PackedColorArray()
## The regions of the positions where the player would overlap each rotated
## box, then each hull: shape i is rotated box i, or hull i - obb_centre.size().
## shape_min and shape_max bound it along the world axes, and its other faces
## are slabs shape_slabs[i] to shape_slabs[i + 1] - 1: positions p with
## slab_lo < slab_n.dot(p) < slab_hi. shape_upright is 1 if every side is
## vertical and as tall as the solid.
var shape_min := PackedVector3Array()
var shape_max := PackedVector3Array()
var shape_upright := PackedByteArray()
var shape_slabs := PackedInt32Array([0])
var slab_n := PackedVector3Array()
var slab_lo := PackedFloat32Array()
var slab_hi := PackedFloat32Array()
## The boxes by where they are on X and Z (see Grid in map.rs). Cell
## row * grid_cols + col lists grid_items[grid_cells[i]] up to
## grid_items[grid_cells[i + 1]]: every box whose region reaches into it,
## axis-aligned boxes by index, rotated ones after them and hulls after those,
## ascending. Rotated boxes and hulls are numbered box_min.size() + their
## shape index.
var grid_min := Vector2.ZERO
var grid_cols := 0
var grid_rows := 0
var grid_cells := PackedInt32Array([0])
var grid_items := PackedInt32Array()
var spawns: Array[Dictionary] = []  # {pos: Vector3, yaw: float, team: int (-1 for any, P.SPAWN_FFA for modes without teams)}
## Weapon spawners, in map order: {pos: Vector3, weapon: int}. `weapon` is
## P.WEAPON_NONE for one that picks at random.
var weapons: Array[Dictionary] = []
## Vehicle spawners, in map order: {pos: Vector3, yaw: float, kind: int}.
## `pos` is the ground under the vehicle's centre.
var vehicles: Array[Dictionary] = []
## Where each health pack sits, in map order: the bottom of its box.
var health_packs := PackedVector3Array()
## Where each barrel stands, in map order: the middle of its bottom.
var barrels := PackedVector3Array()
## Capture the flag's bases, in map order: {pos: Vector3, team: int}.
var flags: Array[Dictionary] = []
## Conquest's points, in map order, on the ground.
var points := PackedVector3Array()
## The `decor box` and `decor hull` statements, parsed as a map of their own
## (same name and bounds) so they're drawn but never collide; null if there
## are none.
var decor = null
## "day" or "night", from the `sky` statement; only clients use it.
var sky := "day"
## Lights, in map order: {pos: Vector3, range: float, colour: Color}.
## `colour` is NO_COLOUR when the statement gives none.
var lights: Array[Dictionary] = []
## Empty if the text parsed.
var error := ""


## Parses map text. Check `error` on the result. This trusts the server to
## have validated spawns, so it only checks what collision depends on.
static func parse(text: String):
	var m = load("res://net/map.gd").new()
	var lines := text.split("\n")
	var saw_magic := false
	# Hulls go after every rotated box in the shape arrays, so they're built
	# once all the lines are read: [line number, vertices, faces].
	var hulls := []
	# The decor map's text: its statements, the magic, name and bounds, each
	# on its own line so errors give the right line number.
	var decor_lines := PackedStringArray()
	decor_lines.resize(lines.size())
	var has_decor := false
	for i in lines.size():
		var line := lines[i].get_slice("#", 0).strip_edges()
		if line.is_empty():
			continue
		if not saw_magic:
			if line != MAGIC:
				m.error = "line %d: expected \"%s\"" % [i + 1, MAGIC]
				return m
			saw_magic = true
			decor_lines[i] = line
			continue
		var words := line.split(" ", false)
		if words[0] == "name" or words[0] == "bounds":
			decor_lines[i] = line
		elif words[0] == "decor":
			if words.size() < 2 or (words[1] != "box" and words[1] != "hull"):
				m.error = "line %d: decor takes a box or hull" % (i + 1)
				return m
			decor_lines[i] = " ".join(words.slice(1))
			has_decor = true
			continue
		# `weapon X Y Z NAME` and `vehicle X Y Z YAW KIND`: the names aren't
		# numbers.
		var weapon_name := ""
		if words[0] == "weapon" and words.size() == 5:
			weapon_name = words[4]
			words = words.slice(0, 4)
		var team_name := ""
		if words[0] == "spawn" and words.size() == 6:
			team_name = words[5]
			words = words.slice(0, 5)
		if words[0] == "flag" and words.size() == 5:
			team_name = words[4]
			words = words.slice(0, 4)
		var vehicle_name := "car"
		if words[0] == "vehicle" and words.size() == 6:
			vehicle_name = words[5]
			words = words.slice(0, 5)
		if words[0] == "sky":
			if words.size() != 2 or (words[1] != "day" and words[1] != "night"):
				m.error = "line %d: sky takes day or night" % (i + 1)
				return m
			m.sky = words[1]
			continue
		# `box ... colour RRGGBB`, `hull ... colour RRGGBB` and `light ... colour RRGGBB`
		var colour := NO_COLOUR
		if (words[0] == "box" or words[0] == "hull" or words[0] == "light") and words.size() >= 3 and words[-2] == "colour":
			if words[-1].length() != 6 or not words[-1].is_valid_hex_number():
				m.error = "line %d: colour must be RRGGBB in hex" % (i + 1)
				return m
			colour = Color.html(words[-1])
			words = words.slice(0, -2)
		if words[0] == "hull":
			var hull := _parse_hull(words.slice(1))
			if hull.is_empty():
				m.error = "line %d: bad hull" % (i + 1)
				return m
			if hulls.size() == MAX_HULLS:
				m.error = "line %d: more than %d hulls" % [i + 1, MAX_HULLS]
				return m
			hulls.append([i + 1, hull[0], hull[1]])
			m.hull_colour.append(colour)
			continue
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
				if nums.size() != 6 and nums.size() != 9:
					m.error = "line %d: box takes 6 or 9 numbers" % (i + 1)
					return m
				var lo := Vector3(nums[0], nums[1], nums[2])
				var hi := Vector3(nums[3], nums[4], nums[5])
				if nums.size() == 9 and (nums[6] != 0.0 or nums[7] != 0.0 or nums[8] != 0.0):
					m._add_obb(lo, hi, Vector3(nums[6], nums[7], nums[8]))
					m.obb_colour.append(colour)
				else:
					m.box_min.append(lo)
					m.box_max.append(hi)
					m.box_colour.append(colour)
			"spawn":
				if nums.size() != 4:
					m.error = "line %d: spawn takes 4 numbers and an optional team" % (i + 1)
					return m
				var team := -1 if team_name.is_empty() else P.SPAWN_FFA if team_name == "ffa" else P.team_id(team_name)
				if team == -1 and not team_name.is_empty():
					m.error = "line %d: unknown team %s" % [i + 1, team_name]
					return m
				m.spawns.append({"pos": Vector3(nums[0], nums[1], nums[2]), "yaw": nums[3], "team": team})
			"weapon":
				if nums.size() != 3:
					m.error = "line %d: weapon takes 3 numbers and an optional weapon name" % (i + 1)
					return m
				var id := P.WEAPON_NONE if weapon_name.is_empty() else P.weapon_id(weapon_name)
				if id < 0:
					m.error = "line %d: unknown weapon %s" % [i + 1, weapon_name]
					return m
				m.weapons.append({"pos": Vector3(nums[0], nums[1], nums[2]), "weapon": id})
			"vehicle":
				if nums.size() != 4:
					m.error = "line %d: vehicle takes 4 numbers and an optional vehicle name" % (i + 1)
					return m
				var kind := P.vehicle_kind(vehicle_name)
				if kind < 0:
					m.error = "line %d: unknown vehicle %s" % [i + 1, vehicle_name]
					return m
				m.vehicles.append({"pos": Vector3(nums[0], nums[1], nums[2]), "yaw": nums[3], "kind": kind})
			"health":
				if nums.size() != 3:
					m.error = "line %d: health takes 3 numbers" % (i + 1)
					return m
				m.health_packs.append(Vector3(nums[0], nums[1], nums[2]))
			"barrel":
				if nums.size() != 3:
					m.error = "line %d: barrel takes 3 numbers" % (i + 1)
					return m
				m.barrels.append(Vector3(nums[0], nums[1], nums[2]))
			"flag":
				var team := P.team_id(team_name)
				if nums.size() != 3 or team < 0:
					m.error = "line %d: flag takes 3 numbers and a team" % (i + 1)
					return m
				m.flags.append({"pos": Vector3(nums[0], nums[1], nums[2]), "team": team})
			"point":
				if nums.size() != 3:
					m.error = "line %d: point takes 3 numbers" % (i + 1)
					return m
				m.points.append(Vector3(nums[0], nums[1], nums[2]))
			"light":
				if nums.size() != 4 or not (nums[3] > 0.0 and nums[3] <= MAX_LIGHT_RANGE):
					m.error = "line %d: light takes 3 numbers and a range up to %s" % [i + 1, MAX_LIGHT_RANGE]
					return m
				if m.lights.size() == MAX_LIGHTS:
					m.error = "line %d: more than %d lights" % [i + 1, MAX_LIGHTS]
					return m
				m.lights.append({"pos": Vector3(nums[0], nums[1], nums[2]), "range": nums[3], "colour": colour})
			_:
				m.error = "line %d: unknown keyword %s" % [i + 1, words[0]]
				return m
	if not saw_magic:
		m.error = "empty map"
	elif m.name.is_empty() or m.bounds == Vector4.ZERO:
		m.error = "missing name or bounds"
	else:
		for hull in hulls:
			var why: String = m._add_hull(hull[1], hull[2])
			if not why.is_empty():
				m.error = "line %d: hull %s" % [hull[0], why]
				return m
		m._build_grid()
		if has_decor:
			m.decor = parse("\n".join(decor_lines))
			m.error = m.decor.error
	return m


## A hull statement's words after `hull` (and before any colour), as
## [vertices, faces], each face a PackedInt32Array of vertex indices. Empty if
## a number or index doesn't parse; _add_hull checks the rest.
static func _parse_hull(words: PackedStringArray) -> Array:
	var verts := PackedVector3Array()
	var faces: Array[PackedInt32Array] = []
	var coords := []
	for w in words:
		if w == "|":
			faces.append(PackedInt32Array())
		elif faces.is_empty():
			if not w.is_valid_float():
				return []
			coords.append(w.to_float())
		elif w.is_valid_int() and w.to_int() >= 0:
			faces[-1].append(w.to_int())
		else:
			return []
	if coords.size() % 3 != 0:
		return []
	for k in range(0, coords.size(), 3):
		verts.append(Vector3(coords[k], coords[k + 1], coords[k + 2]))
	return [verts, faces]


## Axis-aligned and rotated boxes and hulls together.
func box_count() -> int:
	return box_min.size() + shape_min.size()


## Clamps a player position so their collision box stays in bounds.
func clamp_to_bounds(pos: Vector3) -> Vector3:
	var r := P.PLAYER_HALF_WIDTH
	pos.x = clampf(pos.x, bounds.x + r, bounds.z - r)
	pos.z = clampf(pos.z, bounds.y + r, bounds.w - r)
	return pos


## True if a player at `pos`, crouched or not, is inside the bounds and clear
## of every box.
func player_fits(pos: Vector3, crouched := false) -> bool:
	if pos.y < 0.0 or clamp_to_bounds(pos) != pos:
		return false
	var me_min := _player_min(pos)
	var me_max := _player_max(pos, crouched)
	var near := _near(pos, pos)
	var split := near.bsearch(box_min.size())
	for k in split:
		var i := near[k]
		if _overlaps_except(me_min, me_max, box_min[i], box_max[i], -1):
			return false
	var shrink := _shrink(crouched)
	for k in range(split, near.size()):
		if _shape_contains(near[k] - box_min.size(), pos, shrink):
			return false
	return true


## How tall a player's collision box is, standing or crouched.
static func player_height(crouched: bool) -> float:
	return P.PLAYER_HEIGHT - P.CROUCH_DROP if crouched else P.PLAYER_HEIGHT


## Moves a player along one axis (0 = X, 1 = Y, 2 = Z), stopping at the first
## box in the way. Returns [new position, whether a box stopped it, whether
## that box's sides are taller than a step, the outward normal of the rotated
## box or hull face that stopped it or Vector3.ZERO].
func sweep_axis(pos: Vector3, axis: int, delta: float, crouched := false) -> Array:
	var me_min := _player_min(pos)
	var me_max := _player_max(pos, crouched)
	var lo := 0.0 if axis == 1 else P.PLAYER_HALF_WIDTH
	var hi := player_height(crouched) if axis == 1 else P.PLAYER_HALF_WIDTH
	var target: float = pos[axis] + delta
	var end := pos
	end[axis] = target
	var near := _near(pos, end)
	var split := near.bsearch(box_min.size())
	var blocked := false
	# The top of the nearest box in the way.
	var top := 0.0
	for k in split:
		var i := near[k]
		var b_min := box_min[i]
		var b_max := box_max[i]
		if not _overlaps_except(me_min, me_max, b_min, b_max, axis):
			continue
		if delta > 0.0 and me_max[axis] <= b_min[axis] + COLLISION_EPS:
			var limit: float = b_min[axis] - hi
			if limit < target:
				target = limit
				blocked = true
				top = b_max.y
		elif delta < 0.0 and me_min[axis] >= b_max[axis] - COLLISION_EPS:
			var limit: float = b_max[axis] + lo
			if limit > target:
				target = limit
				blocked = true
				top = b_max.y
	# A box whose top is above this can't be stepped onto from here.
	var step_top := pos.y + P.STEP_HEIGHT + COLLISION_EPS
	var wall := blocked and top > step_top
	var normal := Vector3.ZERO
	if delta != 0.0 and not shape_min.is_empty():
		var s := signf(delta)
		var dir := Vector3.ZERO
		dir[axis] = s
		var shrink := _shrink(crouched)
		for k in range(split, near.size()):
			var i := near[k] - box_min.size()
			if not _inside_except(shape_min[i], shape_max[i], pos, axis):
				continue
			var e := _enter(shape_min[i], shape_max[i], shape_slabs[i], shape_slabs[i + 1], pos, dir, shrink)
			if e.w == INF:
				continue
			var limit: float = pos[axis] + s * e.w
			if (s > 0.0 and limit < target) or (s < 0.0 and limit > target):
				target = limit
				blocked = true
				wall = shape_upright[i] == 1 and shape_max[i].y > step_top
				normal = Vector3(e.x, e.y, e.z)
	pos[axis] = target
	return [pos, blocked, wall, normal]


## Moves a player along X or Z, then deals with whatever stopped them: a
## `resting` player steps up onto it if that gets farther and lands on
## walkable ground, and a steep rotated box or hull face makes them slide
## along it.
## Mirrors walk_axis in map.rs.
func walk_axis(pos: Vector3, axis: int, delta: float, resting: bool, crouched := false) -> Vector3:
	var flat: Array = sweep_axis(pos, axis, delta, crouched)
	var stopped: Vector3 = flat[0]
	if not flat[1]:
		return stopped
	if resting and not flat[2]:
		var up: Vector3 = sweep_axis(pos, 1, P.STEP_HEIGHT, crouched)[0]
		var across: Vector3 = sweep_axis(up, axis, delta, crouched)[0]
		var s := signf(delta)
		if (across[axis] - pos[axis]) * s > (stopped[axis] - pos[axis]) * s:
			var down: Vector3 = sweep_axis(across, 1, pos.y - up.y, crouched)[0]
			down.y = maxf(down.y, 0.0)
			if on_ground(down, crouched):
				return down
	var n: Vector3 = flat[3]
	if n != Vector3.ZERO and absf(n.y) < P.WALKABLE_NORMAL_Y:
		return _slide(pos, axis, delta, stopped, n, crouched)
	return stopped


## Where a player who was standing on something, and has walked down a slope
## or off a step, lands: on walkable ground at most STEP_HEIGHT below. Null if
## there isn't any.
func snap_down(pos: Vector3, crouched := false):
	var swept: Array = sweep_axis(pos, 1, -P.STEP_HEIGHT, crouched)
	var p: Vector3 = swept[0]
	if p.y <= 0.0:
		p.y = 0.0
	elif not swept[1]:
		return null
	return p if on_ground(p, crouched) else null


## True if the player is standing on the floor or on walkable ground.
func on_ground(pos: Vector3, crouched := false) -> bool:
	if pos.y <= COLLISION_EPS:
		return true
	var me_min := _player_min(pos)
	var me_max := _player_max(pos, crouched)
	var near := _near(pos, pos)
	var split := near.bsearch(box_min.size())
	for k in split:
		var i := near[k]
		if absf(me_min.y - box_max[i].y) <= COLLISION_EPS and _overlaps_except(me_min, me_max, box_min[i], box_max[i], 1):
			return true
	var shrink := _shrink(crouched)
	for k in range(split, near.size()):
		var i := near[k] - box_min.size()
		if not _inside_except(shape_min[i], shape_max[i], pos, 1):
			continue
		var e := _enter(shape_min[i], shape_max[i], shape_slabs[i], shape_slabs[i + 1], pos, Vector3.DOWN, shrink)
		if e.w <= COLLISION_EPS and e.y >= P.WALKABLE_NORMAL_Y:
			return true
	return false


## Distance along a unit ray to the first box or the floor, capped at max_t.
## Walks the grid cells under the ray nearest first, as Grid::walk in
## map.rs does, and stops at the first cell that starts past the nearest hit.
func raycast(origin: Vector3, dir: Vector3, max_t: float) -> float:
	var best := max_t
	if dir.y < 0.0:
		best = minf(best, -origin.y / dir.y)
	if grid_cols == 0:
		return maxf(best, 0.0)
	var px := origin.x - grid_min.x
	var pz := origin.z - grid_min.y
	# The part of the ray over the grid.
	var t := 0.0
	var t_end := INF
	for a in 2:
		var p := px if a == 0 else pz
		var d := dir.x if a == 0 else dir.z
		var size := (grid_cols if a == 0 else grid_rows) * GRID_CELL
		if absf(d) < PARALLEL:
			if p < 0.0 or p > size:
				return maxf(best, 0.0)
		else:
			var lo := -p / d
			var hi := (size - p) / d
			t = maxf(t, minf(lo, hi))
			t_end = minf(t_end, maxf(lo, hi))
	if t > t_end:
		return maxf(best, 0.0)
	var col := clampi(floori((px + t * dir.x) / GRID_CELL), 0, grid_cols - 1)
	var row := clampi(floori((pz + t * dir.z) / GRID_CELL), 0, grid_rows - 1)
	# Distance along the ray to the next column (or row) edge it crosses, and
	# between one edge and the next.
	var next_x := INF
	var step_x := INF
	if dir.x >= PARALLEL:
		next_x = ((col + 1) * GRID_CELL - px) / dir.x
		step_x = GRID_CELL / dir.x
	elif dir.x <= -PARALLEL:
		next_x = (col * GRID_CELL - px) / dir.x
		step_x = -GRID_CELL / dir.x
	var next_z := INF
	var step_z := INF
	if dir.z >= PARALLEL:
		next_z = ((row + 1) * GRID_CELL - pz) / dir.z
		step_z = GRID_CELL / dir.z
	elif dir.z <= -PARALLEL:
		next_z = (row * GRID_CELL - pz) / dir.z
		step_z = -GRID_CELL / dir.z
	# A box spans several cells, so it can turn up more than once.
	var seen := PackedByteArray()
	seen.resize(box_count())
	while t <= best:
		var cell := row * grid_cols + col
		for k in range(grid_cells[cell], grid_cells[cell + 1]):
			var i := grid_items[k]
			if seen[i] == 1:
				continue
			seen[i] = 1
			var hit := -1.0
			if i < box_min.size():
				hit = _ray_box(origin, dir, box_min[i], box_max[i])
			elif i >= box_min.size() + obb_centre.size():
				hit = _ray_hull(i - box_min.size() - obb_centre.size(), origin, dir)
			else:
				# In the box's own frame.
				i -= box_min.size()
				var o := origin - obb_centre[i]
				var u0 := obb_axes[3 * i]
				var u1 := obb_axes[3 * i + 1]
				var u2 := obb_axes[3 * i + 2]
				var h := obb_half[i]
				hit = _ray_box(Vector3(o.dot(u0), o.dot(u1), o.dot(u2)), Vector3(dir.dot(u0), dir.dot(u1), dir.dot(u2)), -h, h)
			if hit >= 0.0:
				best = minf(best, hit)
		t = minf(next_x, next_z)
		if t > t_end or t == INF:
			break
		if next_x <= next_z:
			if dir.x > 0.0 and col + 1 < grid_cols:
				col += 1
			elif dir.x < 0.0 and col > 0:
				col -= 1
			else:
				break
			next_x += step_x
		else:
			if dir.z > 0.0 and row + 1 < grid_rows:
				row += 1
			elif dir.z < 0.0 and row > 0:
				row -= 1
			else:
				break
			next_z += step_z
	return maxf(best, 0.0)


## FNV-1a over the text with \r removed; matches map::fnv1a on the server.
static func fnv1a(text: String) -> int:
	var h := 0x811c9dc5
	for b in text.to_utf8_buffer():
		if b == 0x0d:
			continue
		h = ((h ^ b) * 0x01000193) & 0xffffffff
	return h


## Lists every box in the grid cells its region reaches into. Mirrors
## Grid::new in map.rs.
func _build_grid() -> void:
	var r := P.PLAYER_HALF_WIDTH + GRID_MARGIN
	var rects: Array[Rect2] = []
	for i in box_min.size():
		rects.append(Rect2(box_min[i].x - r, box_min[i].z - r, 0, 0).expand(Vector2(box_max[i].x + r, box_max[i].z + r)))
	for i in shape_min.size():
		var lo := Vector2(shape_min[i].x - GRID_MARGIN, shape_min[i].z - GRID_MARGIN)
		rects.append(Rect2(lo, Vector2.ZERO).expand(Vector2(shape_max[i].x + GRID_MARGIN, shape_max[i].z + GRID_MARGIN)))
	if rects.is_empty():
		return
	var all := rects[0]
	for q in rects:
		all = all.merge(q)
	grid_min = all.position
	grid_cols = maxi(1, ceili(all.size.x / GRID_CELL))
	grid_rows = maxi(1, ceili(all.size.y / GRID_CELL))
	var lists := []
	for c in grid_cols * grid_rows:
		lists.append(PackedInt32Array())
	for i in rects.size():
		var span := _span(rects[i].position, rects[i].end)
		if span.is_empty():
			continue
		for row in range(span[1], span[3] + 1):
			for col in range(span[0], span[2] + 1):
				lists[row * grid_cols + col].append(i)
	grid_cells = PackedInt32Array()
	for list in lists:
		grid_cells.append(grid_items.size())
		grid_items.append_array(list)
	grid_cells.append(grid_items.size())


## The cells the rectangle lo..hi on X and Z touches, as [first column,
## first row, last column, last row], or empty if it misses the grid.
func _span(lo: Vector2, hi: Vector2) -> PackedInt32Array:
	var c0 := floori((lo.x - grid_min.x) / GRID_CELL)
	var r0 := floori((lo.y - grid_min.y) / GRID_CELL)
	var c1 := floori((hi.x - grid_min.x) / GRID_CELL)
	var r1 := floori((hi.y - grid_min.y) / GRID_CELL)
	if grid_cols == 0 or c1 < 0 or r1 < 0 or c0 >= grid_cols or r0 >= grid_rows:
		return PackedInt32Array()
	return PackedInt32Array([maxi(c0, 0), maxi(r0, 0), mini(c1, grid_cols - 1), mini(r1, grid_rows - 1)])


## The boxes a player could touch on the way from a to b, in grid numbering
## (shape i is box_min.size() + i), ascending.
func _near(a: Vector3, b: Vector3) -> PackedInt32Array:
	var span := _span(Vector2(minf(a.x, b.x), minf(a.z, b.z)), Vector2(maxf(a.x, b.x), maxf(a.z, b.z)))
	if span.is_empty():
		return span
	if span[0] == span[2] and span[1] == span[3]:
		var cell := span[1] * grid_cols + span[0]
		return grid_items.slice(grid_cells[cell], grid_cells[cell + 1])
	var all := PackedInt32Array()
	for row in range(span[1], span[3] + 1):
		for col in range(span[0], span[2] + 1):
			var cell := row * grid_cols + col
			all.append_array(grid_items.slice(grid_cells[cell], grid_cells[cell + 1]))
	all.sort()
	var near := PackedInt32Array()
	for i in all:
		if near.is_empty() or near[-1] != i:
			near.append(i)
	return near


## Adds a rotated box: lo..hi before rotation, turned about its centre by
## Ry(yaw) * Rx(pitch) * Rz(roll), with `angles` = (yaw, pitch, roll).
## Mirrors Obb::new in map.rs.
func _add_obb(lo: Vector3, hi: Vector3, angles: Vector3) -> void:
	var centre := (lo + hi) * 0.5
	var half := (hi - lo) * 0.5
	var sy := sin(angles.x)
	var cy := cos(angles.x)
	var sp := sin(angles.y)
	var cp := cos(angles.y)
	var sr := sin(angles.z)
	var cr := cos(angles.z)
	var axes: Array[Vector3] = [
		Vector3(cy * cr + sy * sp * sr, cp * sr, cy * sp * sr - sy * cr),
		Vector3(sy * sp * cr - cy * sr, cp * cr, sy * sr + cy * sp * cr),
		Vector3(sy * cp, -sp, cy * cp),
	]
	var region_min := Vector3.ZERO
	var region_max := Vector3.ZERO
	for a in 3:
		var f := _obb_faces(AXES[a], centre, half, axes)
		region_min[a] = f.x
		region_max[a] = f.y
	var first := slab_n.size()
	var candidates: Array[Vector3] = axes.duplicate()
	for w in AXES:
		for u in axes:
			candidates.append(w.cross(u))
	for c in candidates:
		var l := c.length()
		if l < PARALLEL:
			continue
		var n := c * (1.0 / l)
		var parallel := false
		for m in AXES:
			parallel = parallel or n.cross(m).length() < PARALLEL
		for k in range(first, slab_n.size()):
			parallel = parallel or n.cross(slab_n[k]).length() < PARALLEL
		if parallel:
			continue
		var f := _obb_faces(n, centre, half, axes)
		slab_n.append(n)
		slab_lo.append(f.x)
		slab_hi.append(f.y)
	obb_centre.append(centre)
	obb_half.append(half)
	obb_axes.append_array(axes)
	shape_min.append(region_min)
	shape_max.append(region_max)
	shape_upright.append(1 if angles.y == 0.0 and angles.z == 0.0 else 0)
	shape_slabs.append(slab_n.size())


## Checks a hull and adds it, after every rotated box. Returns why it's
## rejected, or "" if it isn't. Mirrors Hull::new in map.rs.
func _add_hull(verts: PackedVector3Array, faces: Array[PackedInt32Array]) -> String:
	if verts.size() < 4 or verts.size() > MAX_HULL_VERTS:
		return "takes 4 to %d vertices, got %d" % [MAX_HULL_VERTS, verts.size()]
	if faces.size() < 4 or faces.size() > MAX_HULL_FACES:
		return "takes 4 to %d faces, got %d" % [MAX_HULL_FACES, faces.size()]
	var normals := PackedVector3Array()
	var used := PackedByteArray()
	used.resize(verts.size())
	for f in faces.size():
		var face := faces[f]
		if face.size() < 3:
			return "face %d has fewer than 3 vertices" % f
		for k in face.size():
			if face[k] >= verts.size():
				return "face %d has an index past the last vertex" % f
			if face.find(face[k]) != k:
				return "face %d repeats a vertex" % f
			used[face[k]] = 1
		var a := verts[face[0]]
		var c := (verts[face[1]] - a).cross(verts[face[2]] - a)
		var l := c.length()
		if l < PARALLEL:
			return "face %d starts with three vertices in a line" % f
		var n := c * (1.0 / l)
		var d := n.dot(a)
		for k in range(3, face.size()):
			if absf(n.dot(verts[face[k]]) - d) > HULL_TOLERANCE:
				return "face %d isn't flat" % f
		for v in verts:
			if n.dot(v) - d > HULL_TOLERANCE:
				return "isn't convex, or face %d is wound clockwise" % f
		for m in normals:
			if n.cross(m).length() < PARALLEL and n.dot(m) > 0.0:
				return "face %d faces the same way as an earlier one" % f
		normals.append(n)
		hull_normal.append(n)
		hull_d.append(d)
	if used.has(0):
		return "vertex %d isn't in any face" % used.find(0)
	# Closed: every edge is one face's a -> b and another's b -> a.
	var edges := {}
	for face in faces:
		for k in face.size():
			var edge := Vector2i(face[k], face[(k + 1) % face.size()])
			if edges.has(edge):
				return "faces don't close up: every edge must be in exactly two faces, once each way"
			edges[edge] = true
	for edge: Vector2i in edges:
		if not edges.has(Vector2i(edge.y, edge.x)):
			return "faces don't close up: every edge must be in exactly two faces, once each way"

	var dirs := PackedVector3Array()
	for face in faces:
		for k in face.size():
			var e := verts[face[(k + 1) % face.size()]] - verts[face[k]]
			var l := e.length()
			if l < PARALLEL:
				continue
			e = e * (1.0 / l)
			var parallel := false
			for m in dirs:
				parallel = parallel or e.cross(m).length() < PARALLEL
			if not parallel:
				dirs.append(e)
	var region_min := Vector3.ZERO
	var region_max := Vector3.ZERO
	for a in 3:
		var f := _hull_faces(AXES[a], verts)
		region_min[a] = f.x
		region_max[a] = f.y
	var candidates := normals.duplicate()
	for w in AXES:
		for e in dirs:
			candidates.append(w.cross(e))
	var first := slab_n.size()
	for c in candidates:
		var l := c.length()
		if l < PARALLEL:
			continue
		var n := c * (1.0 / l)
		var parallel := false
		for m in AXES:
			parallel = parallel or n.cross(m).length() < PARALLEL
		for k in range(first, slab_n.size()):
			parallel = parallel or n.cross(slab_n[k]).length() < PARALLEL
		if parallel:
			continue
		if slab_n.size() - first + 3 == MAX_HULL_AXES:
			return "needs more than %d collision axes; give it fewer faces" % MAX_HULL_AXES
		var f := _hull_faces(n, verts)
		slab_n.append(n)
		slab_lo.append(f.x)
		slab_hi.append(f.y)
	var upright := 1
	for n in normals:
		if n.y != 0.0 and (n.x != 0.0 or n.z != 0.0):
			upright = 0
	var base := hull_verts.size()
	hull_verts.append_array(verts)
	hull_vert_first.append(hull_verts.size())
	for face in faces:
		for k in face:
			hull_corners.append(base + k)
		hull_corner_first.append(hull_corners.size())
	hull_face_first.append(hull_normal.size())
	shape_min.append(region_min)
	shape_max.append(region_max)
	shape_upright.append(upright)
	shape_slabs.append(slab_n.size())
	return ""


## The positions between a hull region's faces with unit normal n, as (lo, hi).
static func _hull_faces(n: Vector3, verts: PackedVector3Array) -> Vector2:
	var lo := INF
	var hi := -INF
	for v in verts:
		var x := n.dot(v)
		lo = minf(lo, x)
		hi = maxf(hi, x)
	var ext: float = P.PLAYER_HALF_WIDTH * (absf(n.x) + absf(n.z)) + P.PLAYER_HEIGHT / 2.0 * absf(n.y)
	# The player's centre is PLAYER_HEIGHT / 2 above their feet.
	var off: float = P.PLAYER_HEIGHT / 2.0 * n.y
	return Vector2(lo - (ext + off), hi + (ext - off))


## The positions between a rotated box region's faces with unit normal n,
## as (lo, hi).
static func _obb_faces(n: Vector3, centre: Vector3, half: Vector3, axes: Array[Vector3]) -> Vector2:
	var r: float = half.x * absf(n.dot(axes[0])) + half.y * absf(n.dot(axes[1])) + half.z * absf(n.dot(axes[2])) \
		+ P.PLAYER_HALF_WIDTH * (absf(n.x) + absf(n.z)) + P.PLAYER_HEIGHT / 2.0 * absf(n.y)
	# The player's centre is PLAYER_HEIGHT / 2 above their feet.
	var mid: float = n.dot(centre) - P.PLAYER_HEIGHT / 2.0 * n.y
	return Vector2(mid - r, mid + r)


## Where a player at p moving along unit dir first touches a convex region:
## the positions inside region_min..region_max and slabs first..last - 1,
## moved for a player `shrink` shorter than standing (see _shrunk). Returns
## the outward normal of the face touched in xyz and the distance in w, or
## NO_HIT. Mirrors enter() in map.rs.
func _enter(region_min: Vector3, region_max: Vector3, first: int, last: int, p: Vector3, dir: Vector3, shrink := 0.0) -> Vector4:
	var hit := -INF
	var normal := Vector3.ZERO
	var t_in := -INF
	var t_out := INF
	for k in range(first - 3, last):
		var n: Vector3
		var lo: float
		var hi: float
		if k < first:
			var a := k - first + 3
			n = AXES[a]
			lo = region_min[a]
			hi = region_max[a]
		else:
			n = slab_n[k]
			lo = slab_lo[k]
			hi = slab_hi[k]
		var faces := _shrunk(n, lo, hi, shrink)
		lo = faces.x
		hi = faces.y
		var x := n.dot(p)
		var v := n.dot(dir)
		if absf(v) < PARALLEL:
			if not (x > lo + COLLISION_EPS and x < hi - COLLISION_EPS):
				return NO_HIT
			continue
		var near := lo if v > 0.0 else hi
		var far := hi if v > 0.0 else lo
		var eps := COLLISION_EPS if v > 0.0 else -COLLISION_EPS
		var h := (near - x) / v
		if h > hit:
			hit = h
			normal = -n if v > 0.0 else n
		t_in = maxf(t_in, (near + eps - x) / v)
		t_out = minf(t_out, (far - eps - x) / v)
	if t_in >= 0.0 and t_in < t_out:
		return Vector4(normal.x, normal.y, normal.z, maxf(hit, -COLLISION_EPS))
	return NO_HIT


## The rest of a move along `axis` that a steep rotated face with outward
## normal n stopped at `stopped`, redirected level along the face.
func _slide(pos: Vector3, axis: int, delta: float, stopped: Vector3, n: Vector3, crouched: bool) -> Vector3:
	var s := signf(delta)
	var h := sqrt(n.x * n.x + n.z * n.z)
	var mx := n.x / h
	var mz := n.z / h
	var along := Vector3.ZERO
	along[axis] = s
	var into := along.x * mx + along.z * mz
	along = Vector3(along.x - into * mx, 0.0, along.z - into * mz)
	var l := along.length()
	var rest: float = absf(delta) - (stopped[axis] - pos[axis]) * s
	if l < PARALLEL or rest <= 0.0:
		return stopped
	return _cast(stopped, along * (1.0 / l), rest * l, crouched)


## Moves a player from pos along unit dir by dist, stopping at the first box
## in the way.
func _cast(pos: Vector3, dir: Vector3, dist: float, crouched: bool) -> Vector3:
	var best := dist
	var below := Vector3(P.PLAYER_HALF_WIDTH, player_height(crouched), P.PLAYER_HALF_WIDTH)
	var beside := Vector3(P.PLAYER_HALF_WIDTH, 0.0, P.PLAYER_HALF_WIDTH)
	var near := _near(pos, pos + dir * dist)
	var split := near.bsearch(box_min.size())
	for k in split:
		var i := near[k]
		var e := _enter(box_min[i] - below, box_max[i] + beside, 0, 0, pos, dir)
		if e.w < INF:
			best = minf(best, e.w)
	var shrink := _shrink(crouched)
	for k in range(split, near.size()):
		var i := near[k] - box_min.size()
		var e := _enter(shape_min[i], shape_max[i], shape_slabs[i], shape_slabs[i + 1], pos, dir, shrink)
		if e.w < INF:
			best = minf(best, e.w)
	return pos + dir * best


## True if a player at p, `shrink` shorter than standing, overlaps shape i
## by more than COLLISION_EPS. Mirrors Shape::contains in map.rs.
func _shape_contains(i: int, p: Vector3, shrink: float) -> bool:
	for k in range(shape_slabs[i] - 3, shape_slabs[i + 1]):
		var n: Vector3
		var faces: Vector2
		if k < shape_slabs[i]:
			var a := k - shape_slabs[i] + 3
			n = AXES[a]
			faces = _shrunk(n, shape_min[i][a], shape_max[i][a], shrink)
		else:
			n = slab_n[k]
			faces = _shrunk(n, slab_lo[k], slab_hi[k], shrink)
		var x := n.dot(p)
		if not (x > faces.x + COLLISION_EPS and x < faces.y - COLLISION_EPS):
			return false
	return true


## How much shorter than standing a player's collision box is.
static func _shrink(crouched: bool) -> float:
	return P.CROUCH_DROP if crouched else 0.0


## A rotated box or hull region's face pair (lo, hi) along unit n, built for standing
## players, moved for one `shrink` shorter. Mirrors shrunk() in map.rs.
static func _shrunk(n: Vector3, lo: float, hi: float, shrink: float) -> Vector2:
	return Vector2(lo + shrink * maxf(n.y, 0.0), hi - shrink * maxf(-n.y, 0.0))


static func _player_min(pos: Vector3) -> Vector3:
	return Vector3(pos.x - P.PLAYER_HALF_WIDTH, pos.y, pos.z - P.PLAYER_HALF_WIDTH)


static func _player_max(pos: Vector3, crouched := false) -> Vector3:
	return Vector3(pos.x + P.PLAYER_HALF_WIDTH, pos.y + player_height(crouched), pos.z + P.PLAYER_HALF_WIDTH)


static func _overlaps_except(a_min: Vector3, a_max: Vector3, b_min: Vector3, b_max: Vector3, skip: int) -> bool:
	for i in 3:
		if i == skip:
			continue
		if not (a_min[i] < b_max[i] - COLLISION_EPS and a_max[i] > b_min[i] + COLLISION_EPS):
			return false
	return true


## The point p strictly inside r_min..r_max on the two axes other than skip.
static func _inside_except(r_min: Vector3, r_max: Vector3, p: Vector3, skip: int) -> bool:
	for i in 3:
		if i == skip:
			continue
		if not (p[i] > r_min[i] + COLLISION_EPS and p[i] < r_max[i] - COLLISION_EPS):
			return false
	return true


## Distance along a unit ray to hull i: where it has entered every face's
## plane. -1 if it misses or starts inside. Mirrors Hull::ray in map.rs.
func _ray_hull(i: int, origin: Vector3, dir: Vector3) -> float:
	var t0 := -INF
	var t1 := INF
	for f in range(hull_face_first[i], hull_face_first[i + 1]):
		var n := hull_normal[f]
		# How far outside the plane the ray starts.
		var x := n.dot(origin) - hull_d[f]
		var v := n.dot(dir)
		if absf(v) < 1e-8:
			if x > 0.0:
				return -1.0
			continue
		var t := -x / v
		if v < 0.0:
			t0 = maxf(t0, t)
		else:
			t1 = minf(t1, t)
	return t0 if t0 <= t1 and t0 >= 0.0 else -1.0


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
