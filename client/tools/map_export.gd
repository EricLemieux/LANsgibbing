extends RefCounted
## Turns a Godot map scene into the text format the server loads (see
## protocol/PROTOCOL.md). tools/export_map.gd runs it from the command line,
## and the editor's Map tab (addons/map_editor) when a map scene is saved.
##
## Scene rules:
## - Every CSGBox3D, and every MeshInstance3D with a BoxMesh, becomes a solid
##   box. Boxes can be moved, scaled and rotated, so a tilted box makes a ramp.
##   A box turned only by quarter turns is written as an axis-aligned one,
##   which collides faster. A rotated box under a parent with uneven scale
##   comes out sheared, which the format can't describe, so that's an error.
##   A box whose material (CSGBox3D.material, or the mesh box's
##   material_override or mesh material) is a StandardMaterial3D takes its
##   albedo colour; the Map tab sets these. Other boxes get the game's default.
## - Every other MeshInstance3D with a mesh (a PrismMesh wedge, a CylinderMesh
##   pillar, an ArrayMesh rock) becomes a hull, a convex solid with flat
##   faces, coloured the same way. The mesh must be convex; split a concave
##   shape into convex pieces. Its corners are welded within WELD, triangles
##   in one plane become one face, and it must stay within the hull limits in
##   net/map.gd (32 faces, 64 vertices), so a cylinder wants 30 sides or
##   fewer and one ring.
## - A box or hull is decoration if it, or any node above it, has DECOR
##   metadata set to true (the Map tab's Decoration checkbox). Clients draw
##   decoration, but nothing collides with it: players, bullets, rockets and
##   vehicles go through. It leaves out the play area. Spawns and other
##   markers under a decoration group still export as usual.
## - Every SpawnPoint node (tools/spawn_point.gd; Add Node > SpawnPoint), and
##   every other Marker3D whose name starts with "Spawn", is a spawn point.
##   Its Y rotation is the direction players face when they spawn there. A
##   SpawnPoint's team, if it has one, keeps it for that team in team modes,
##   or for modes without teams if it's free for all (`ffa`).
## - Every WeaponSpawner node (tools/weapon_spawner.gd; Add Node >
##   WeaponSpawner) is a weapon spawner, for the weapon picked in its
##   inspector, or a random one.
## - Every VehicleSpawner node (tools/vehicle_spawner.gd; Add Node >
##   VehicleSpawner) is a vehicle spawner, for the kind picked in its
##   inspector. Its origin is the ground under the vehicle's centre, and the
##   vehicle faces along its Y rotation.
## - Every HealthPack node (tools/health_pack.gd; Add Node > HealthPack) is a
##   health pack sitting at its origin.
## - Every Barrel node (tools/barrel.gd; Add Node > Barrel) is an explosive
##   barrel standing on its origin.
## - Every FlagBase node (tools/flag_base.gd; Add Node > FlagBase) is its
##   team's capture-the-flag base, the flag standing on its origin. At most
##   one per team.
## - Every ControlPoint node (tools/control_point.gd; Add Node >
##   ControlPoint) is a conquest point on the ground at its origin, named A,
##   B, C and so on in scene tree order. At most 8.
## - Every OmniLight3D is a light, drawn only by clients, reaching its range
##   (at most 50 m) in its colour.
## - The scene root's SKY metadata, "day" or "night", picks the map's sky; a
##   map without it is a day map.
## - A scene instanced in the map (a Map tab blueprint, from
##   maps_src/blueprints/) counts as the nodes in it, where the instance is.
## - The play area is the X/Z extent of all solid boxes and hulls. The floor is y = 0.
## - The map name is the output file's name without the extension.

const P := preload("res://net/protocol.gd")
const SpawnPointScript := preload("res://tools/spawn_point.gd")
const SpawnerScript := preload("res://tools/weapon_spawner.gd")
const VehicleSpawnerScript := preload("res://tools/vehicle_spawner.gd")
const HealthPackScript := preload("res://tools/health_pack.gd")
const BarrelScript := preload("res://tools/barrel.gd")
const FlagBaseScript := preload("res://tools/flag_base.gd")
const ControlPointScript := preload("res://tools/control_point.gd")
## Conquest points a map can have; see map.rs.
const MAX_POINTS := 8
const DECIMALS := 0.001
## Hull vertices are written to this step, finer than boxes, so big faces
## stay flat within the parser's tolerance.
const HULL_DECIMALS := 0.0001
## Mesh corners closer than this, in metres, are the same hull vertex.
const WELD := 0.001
const MapScript := preload("res://net/map.gd")## Rotations are written in radians to this step: 10 micrometres of error
## at 1 m from a box's centre.
const ANGLE_DECIMALS := 0.00001
## The metadata entry that makes a node, and every box and hull under it,
## decoration.
const DECOR := "decor"
## The metadata entry on the scene root that makes a map a night map.
const SKY := "sky"

## What a node in a map scene becomes in the map file.
enum Kind { NONE, BOX, SPAWN, WEAPON, VEHICLE, HEALTH, BARREL, HULL, LIGHT, FLAG, POINT }


static func kind_of(node: Node) -> Kind:
	if box_size(node) != Vector3.ZERO:
		return Kind.BOX
	if node is MeshInstance3D and node.mesh != null:
		return Kind.HULL
	if node.get_script() == SpawnerScript:
		return Kind.WEAPON
	if node.get_script() == VehicleSpawnerScript:
		return Kind.VEHICLE
	if node.get_script() == HealthPackScript:
		return Kind.HEALTH
	if node.get_script() == BarrelScript:
		return Kind.BARREL
	if node.get_script() == FlagBaseScript:
		return Kind.FLAG
	if node.get_script() == ControlPointScript:
		return Kind.POINT
	if node is OmniLight3D:
		return Kind.LIGHT
	if node.get_script() == SpawnPointScript or (node is Marker3D and node.get_script() == null and node.name.begins_with("Spawn")):
		return Kind.SPAWN
	return Kind.NONE


## True if `node` is decoration: it or a node above it has DECOR metadata.
## Stops at the scene root, so the editor's own nodes above it don't count.
static func is_decor(node: Node) -> bool:
	while node != null:
		if node.get_meta(DECOR, false):
			return true
		if node.owner == null:
			return false
		node = node.get_parent()
	return false


## The box's size before its transform, or zero if the node isn't a box.
static func box_size(node: Node) -> Vector3:
	if node is CSGBox3D:
		return node.size
	if node is MeshInstance3D and node.mesh is BoxMesh:
		return node.mesh.size
	return Vector3.ZERO


## The colour a box or hull is drawn in, from its material, or transparent
## black if it has none and the game should use its default.
static func box_colour(node: Node) -> Color:
	var mat: Material = null
	if node is CSGBox3D:
		mat = node.material
	elif node is MeshInstance3D:
		mat = node.material_override
		if mat == null and node.mesh is PrimitiveMesh:
			mat = node.mesh.material
		elif mat == null and node.mesh != null and node.mesh.get_surface_count() > 0:
			mat = node.mesh.surface_get_material(0)
	if mat is BaseMaterial3D:
		var c: Color = mat.albedo_color
		c.a = 1.0
		return c
	return Color(0, 0, 0, 0)


## Writes the map for the scene under `root` to the file `out`, an absolute
## path. `source`, the scene's path, goes in a comment at the top. Returns
## {"ok": bool, "message": String}: what it wrote, or why it didn't.
static func write(root: Node, out: String, source: String) -> Dictionary:
	var boxes: Array[Dictionary] = []  # {aabb: AABB in the scene, size, centre, angles: (yaw, pitch, roll), colour, decor}
	var hulls: Array[Dictionary] = []  # {aabb, verts: PackedVector3Array, faces: Array[PackedInt32Array], colour, decor}
	var spawns: Array[Dictionary] = []  # {transform: Transform3D, team: String}, team "" for any
	var weapons: Array[Dictionary] = []  # {pos: Vector3, name: String}, name "" for random
	var vehicles: Array[Dictionary] = []  # {transform: Transform3D, name: String}
	var health_packs: Array[Vector3] = []
	var barrels: Array[Vector3] = []
	var lights: Array[Dictionary] = []  # {pos: Vector3, range: float, colour: Color}
	var flags: Array[Dictionary] = []  # {pos: Vector3, team: String}
	var points: Array[Vector3] = []
	var errors: Array[String] = []
	_collect(root, boxes, hulls, spawns, weapons, vehicles, health_packs, barrels, lights, flags, points, errors)
	for team in P.TEAMS:
		if flags.filter(func(f: Dictionary) -> bool: return f.team == team.name).size() > 1:
			errors.append("more than one %s flag" % team.name)
	if points.size() > MAX_POINTS:
		errors.append("more than %d points" % MAX_POINTS)
	var sky: String = root.get_meta(SKY, "day")
	if sky != "day" and sky != "night":
		errors.append("the root's %s metadata must be day or night, not %s" % [SKY, sky])
	var solids := (boxes + hulls).filter(func(b: Dictionary) -> bool: return not b.decor)
	if solids.is_empty():
		errors.append("no boxes that aren't decoration")
	if spawns.is_empty():
		errors.append("no Spawn markers")
	if not errors.is_empty():
		return {"ok": false, "message": "\n".join(errors)}

	var extent: AABB = solids[0].aabb
	var rotated := 0
	var coloured := 0
	var decor := 0
	for b in solids:
		extent = extent.merge(b.aabb)
	var lines: Array[String] = [
		"lansgibbing-map 1",
		"# Exported from %s. Edit the scene and re-export rather than editing this file." % source,
		"name %s" % out.get_file().get_basename(),
		"bounds %s" % _nums([extent.position.x, extent.position.z, extent.end.x, extent.end.z]),
	]
	if sky != "day":
		lines.append("sky " + sky)
	# Decoration goes after the solids, in the same order.
	var decor_lines: Array[String] = []
	for b in boxes:
		var lo: Vector3 = b.centre - b.size / 2
		var hi: Vector3 = b.centre + b.size / 2
		var line := "box %s" % _nums([lo.x, lo.y, lo.z, hi.x, hi.y, hi.z])
		var angles := _nums([b.angles.x, b.angles.y, b.angles.z], ANGLE_DECIMALS)
		if angles != "0.0 0.0 0.0":
			line += " " + angles
			rotated += 1
		if b.colour.a > 0:
			line += " colour " + b.colour.to_html(false)
			coloured += 1
		if b.decor:
			decor_lines.append("decor " + line)
			decor += 1
		else:
			lines.append(line)
	for h in hulls:
		var parts: Array[String] = []
		for v in h.verts:
			parts.append(_nums([v.x, v.y, v.z], HULL_DECIMALS))
		var line := "hull " + "  ".join(parts)
		for face in h.faces:
			var ids: Array[String] = []
			for k in face:
				ids.append(str(k))
			line += " | " + " ".join(ids)
		if h.colour.a > 0:
			line += " colour " + h.colour.to_html(false)
			coloured += 1
		if h.decor:
			decor_lines.append("decor " + line)
			decor += 1
		else:
			lines.append(line)
	lines.append_array(decor_lines)
	for s in spawns:
		var t: Transform3D = s.transform
		var line := "spawn %s" % _nums([t.origin.x, t.origin.y, t.origin.z, t.basis.get_euler().y])
		lines.append(line if s.team.is_empty() else "%s %s" % [line, s.team])
	for w in weapons:
		var line := "weapon %s" % _nums([w.pos.x, w.pos.y, w.pos.z])
		lines.append(line if w.name.is_empty() else "%s %s" % [line, w.name])
	for v in vehicles:
		var t: Transform3D = v.transform
		lines.append("vehicle %s %s" % [_nums([t.origin.x, t.origin.y, t.origin.z, t.basis.get_euler().y]), v.name])
	for pos in health_packs:
		lines.append("health %s" % _nums([pos.x, pos.y, pos.z]))
	for pos in barrels:
		lines.append("barrel %s" % _nums([pos.x, pos.y, pos.z]))
	for f in flags:
		lines.append("flag %s %s" % [_nums([f.pos.x, f.pos.y, f.pos.z]), f.team])
	for pos in points:
		lines.append("point %s" % _nums([pos.x, pos.y, pos.z]))
	for l in lights:
		lines.append("light %s colour %s" % [_nums([l.pos.x, l.pos.y, l.pos.z, l.range]), l.colour.to_html(false)])

	var f := FileAccess.open(out, FileAccess.WRITE)
	if f == null:
		return {"ok": false, "message": "can't write %s: %s" % [out, error_string(FileAccess.get_open_error())]}
	f.store_string("\n".join(lines) + "\n")
	f.close()
	return {"ok": true, "message": "wrote %s: %d boxes (%d rotated), %d hulls, %d coloured, %d decoration, %d spawns, %d weapon spawners, %d vehicle spawners, %d health packs, %d barrels, %d flags, %d points, %d lights%s" % [
		out, boxes.size(), rotated, hulls.size(), coloured, decor, spawns.size(), weapons.size(), vehicles.size(), health_packs.size(), barrels.size(),
		flags.size(), points.size(), lights.size(), ", night" if sky == "night" else ""]}


static func _collect(node: Node, boxes: Array[Dictionary], hulls: Array[Dictionary], spawns: Array[Dictionary], weapons: Array[Dictionary], vehicles: Array[Dictionary], health_packs: Array[Vector3], barrels: Array[Vector3], lights: Array[Dictionary], flags: Array[Dictionary], points: Array[Vector3], errors: Array[String]) -> void:
	match kind_of(node):
		Kind.HULL:
			var h := hull_of(node)
			if h.has("error"):
				errors.append("%s: %s" % [node.name, h.error])
			else:
				h["colour"] = box_colour(node)
				h["decor"] = is_decor(node)
				hulls.append(h)
		Kind.BOX:
			var size := box_size(node)
			var t := _scene_transform(node)
			var aabb := t * AABB(-size / 2, size)
			var cols := [t.basis.x, t.basis.y, t.basis.z]
			var scale := Vector3(cols[0].length(), cols[1].length(), cols[2].length())
			for i in 3:
				var j := (i + 1) % 3
				if absf(cols[i].dot(cols[j])) > 1e-4 * scale[i] * scale[j]:
					errors.append("%s is sheared by a parent's uneven scale" % node.name)
					return
			var turn := Basis(cols[0] / scale.x, cols[1] / scale.y, cols[2] / scale.z)
			# A box is symmetric, so a mirrored one is the same box turned.
			if turn.determinant() < 0:
				turn.x = -turn.x
			if _quarter_turns(turn):
				boxes.append({"aabb": aabb, "size": aabb.size, "centre": aabb.get_center(), "angles": Vector3.ZERO, "colour": box_colour(node), "decor": is_decor(node)})
			else:
				var e := turn.get_euler()
				boxes.append({"aabb": aabb, "size": size * scale, "centre": t.origin, "angles": Vector3(e.y, e.x, e.z), "colour": box_colour(node), "decor": is_decor(node)})
		Kind.WEAPON:
			if node.weapon != P.WEAPON_NONE and not P.WEAPONS.has(node.weapon):
				errors.append("%s: no weapon with ID %d" % [node.name, node.weapon])
			weapons.append({"pos": _scene_transform(node).origin, "name": node.weapon_name()})
		Kind.VEHICLE:
			if node.kind_name().is_empty():
				errors.append("%s: no vehicle kind %d" % [node.name, node.kind])
			vehicles.append({"transform": _scene_transform(node), "name": node.kind_name()})
		Kind.HEALTH:
			health_packs.append(_scene_transform(node).origin)
		Kind.BARREL:
			barrels.append(_scene_transform(node).origin)
		Kind.FLAG:
			if node.team_name().is_empty():
				errors.append("%s: no team with ID %d" % [node.name, node.team])
			flags.append({"pos": _scene_transform(node).origin, "team": node.team_name()})
		Kind.POINT:
			points.append(_scene_transform(node).origin)
		Kind.LIGHT:
			if not (node.omni_range > 0.0 and node.omni_range <= MapScript.MAX_LIGHT_RANGE):
				errors.append("%s: a light's range must be above 0 and at most %s m" % [node.name, MapScript.MAX_LIGHT_RANGE])
			lights.append({"pos": _scene_transform(node).origin, "range": node.omni_range, "colour": node.light_color})
		Kind.SPAWN:
			var team: String = node.team_name() if node.get_script() == SpawnPointScript else ""
			if node.get_script() == SpawnPointScript and node.team >= 0 and team.is_empty():
				errors.append("%s: no team with ID %d" % [node.name, node.team])
			spawns.append({"transform": _scene_transform(node), "team": team})
		_:
			if node is Marker3D and node.name.begins_with("Weapon"):
				# Weapon spawners used to be markers named for their weapon.
				errors.append("%s: a plain Marker3D isn't a weapon spawner; use a WeaponSpawner node" % node.name)
	for child in node.get_children():
		_collect(child, boxes, hulls, spawns, weapons, vehicles, health_packs, barrels, lights, flags, points, errors)


## A mesh node's shape in the scene as a hull: {aabb, verts, faces}, each
## face a PackedInt32Array of indices into verts, counter-clockwise seen from
## outside, with verts rounded to HULL_DECIMALS. Or {error} saying why it
## can't be one.
static func hull_of(node: MeshInstance3D) -> Dictionary:
	var t := _scene_transform(node)
	var corners := node.mesh.get_faces()
	# Welded corners, and each triangle as three indices into them.
	var points := PackedVector3Array()
	var tris := PackedInt32Array()
	for c in corners:
		var p := t * c
		var k := 0
		while k < points.size() and points[k].distance_to(p) > WELD:
			k += 1
		if k == points.size():
			if points.size() == 4096:
				return {"error": "has far too many corners for a hull"}
			points.append(p)
		tris.append(k)
	var centre := Vector3.ZERO
	for p in points:
		centre += p
	centre /= maxi(points.size(), 1)
	# Planes, each with the corners of the triangles in it: {n, d, corners}.
	# The biggest triangles go first, since a sliver's normal is unreliable:
	# a triangle whose corners all lie on a plane already found joins it.
	var order := range(0, tris.size(), 3)
	var tri_area := func(k: int) -> float:
		return (points[tris[k + 1]] - points[tris[k]]).cross(points[tris[k + 2]] - points[tris[k]]).length()
	order.sort_custom(func(j: int, k: int) -> bool: return tri_area.call(j) > tri_area.call(k))
	var planes: Array[Dictionary] = []
	for k in order:
		var plane: Dictionary = {}
		for q in planes:
			if range(3).all(func(i: int) -> bool: return absf(q.n.dot(points[tris[k + i]]) - q.d) < WELD):
				plane = q
				break
		if plane.is_empty():
			var a := points[tris[k]]
			var c := (points[tris[k + 1]] - a).cross(points[tris[k + 2]] - a)
			if c.length() < 1e-6:
				continue
			var n := c.normalized()
			var d := n.dot(a)
			# Either winding: the inside of a convex mesh is behind every face.
			if n.dot(centre) > d:
				n = -n
				d = -d
			plane = {"n": n, "d": d, "corners": PackedInt32Array()}
			planes.append(plane)
		for i in 3:
			if not plane.corners.has(tris[k + i]):
				plane.corners.append(tris[k + i])
	if planes.size() < 4:
		return {"error": "is flat or empty, so it isn't a solid"}
	for q in planes:
		for p in points:
			if q.n.dot(p) - q.d > WELD:
				return {"error": "isn't convex; split it into convex pieces"}
	if planes.size() > MapScript.MAX_HULL_FACES:
		return {"error": "has %d faces; a hull takes at most %d" % [planes.size(), MapScript.MAX_HULL_FACES]}
	# Each face's outline, then only the corners outlines use.
	var index := {}
	var verts := PackedVector3Array()
	var faces: Array[PackedInt32Array] = []
	for q in planes:
		var face := PackedInt32Array()
		for k in _outline(points, q.corners, q.n):
			if not index.has(k):
				index[k] = verts.size()
				verts.append(points[k].snappedf(HULL_DECIMALS))
			face.append(index[k])
		faces.append(face)
	if verts.size() > MapScript.MAX_HULL_VERTS:
		return {"error": "has %d corners; a hull takes at most %d" % [verts.size(), MapScript.MAX_HULL_VERTS]}
	# The parser takes each face's normal from its first three corners, so
	# start each face where they make the biggest triangle.
	for f in faces.size():
		var face := faces[f]
		var best := 0
		var best_area := -1.0
		for k in face.size():
			var a := verts[face[k]]
			var area := (verts[face[(k + 1) % face.size()]] - a).cross(verts[face[(k + 2) % face.size()]] - a).length()
			if area > best_area:
				best = k
				best_area = area
		faces[f] = face.slice(best) + face.slice(0, best)
	var check = MapScript.new()
	var why: String = check._add_hull(verts, faces)
	if not why.is_empty():
		return {"error": "rounded to %s m, %s" % [HULL_DECIMALS, why]}
	var aabb := AABB(verts[0], Vector3.ZERO)
	for v in verts:
		aabb = aabb.expand(v)
	return {"aabb": aabb, "verts": verts, "faces": faces}


## The corners of `points` listed in `ids`, all in the plane with unit normal
## n, as the outline of the polygon they make: counter-clockwise seen from
## outside (from the side n points to), without corners that lie on an edge.
static func _outline(points: PackedVector3Array, ids: PackedInt32Array, n: Vector3) -> PackedInt32Array:
	var u := n.cross(Vector3.UP if absf(n.y) < 0.9 else Vector3.RIGHT).normalized()
	var v := n.cross(u)
	var order := Array(ids)
	order.sort_custom(func(a: int, b: int) -> bool:
		var pa := Vector2(points[a].dot(u), points[a].dot(v))
		var pb := Vector2(points[b].dot(u), points[b].dot(v))
		return pa.x < pb.x or (pa.x == pb.x and pa.y < pb.y))
	# Andrew's monotone chain, keeping only strict left turns.
	var hull: Array[int] = []
	for pass_ in 2:
		var start := hull.size()
		for k in order:
			while hull.size() >= start + 2:
				var a := points[hull[-2]]
				var b := points[hull[-1]]
				var turn := (b - a).cross(points[k] - a).dot(n)
				if turn > 1e-5 * (b - a).length() * (points[k] - a).length():
					break
				hull.pop_back()
			hull.append(k)
		hull.pop_back()
		order.reverse()
	return PackedInt32Array(hull)


## The node's transform relative to the scene root. Works on a scene that
## isn't in the tree, where global_transform isn't available, and on the one
## open in the editor, whose root's parent isn't a Node3D.
static func _scene_transform(node: Node3D) -> Transform3D:
	var t := node.transform
	var parent := node.get_parent()
	while parent is Node3D:
		t = parent.transform * t
		parent = parent.get_parent()
	return t


## True if every entry of the rotation is 0 or ±1, to within ANGLE_DECIMALS:
## it only swaps and flips axes, so the box is still axis-aligned.
static func _quarter_turns(b: Basis) -> bool:
	for col in [b.x, b.y, b.z]:
		for i in 3:
			if absf(col[i]) > ANGLE_DECIMALS and absf(absf(col[i]) - 1.0) > ANGLE_DECIMALS:
				return false
	return true


static func _nums(values: Array, step := DECIMALS) -> String:
	var parts: Array[String] = []
	for v in values:
		var r := snappedf(v, step)
		# -0 and float noise like 1.0000001 print as plain numbers.
		parts.append(str(r + 0.0 if absf(r) > step / 2 else 0.0))
	return " ".join(parts)
