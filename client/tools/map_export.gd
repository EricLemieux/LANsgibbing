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
## - Every SpawnPoint node (tools/spawn_point.gd; Add Node > SpawnPoint), and
##   every other Marker3D whose name starts with "Spawn", is a spawn point.
##   Its Y rotation is the direction players face when they spawn there. A
##   SpawnPoint's team, if it has one, keeps it for that team in team modes.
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
## - The play area is the X/Z extent of all boxes. The floor is y = 0.
## - The map name is the output file's name without the extension.

const P := preload("res://net/protocol.gd")
const SpawnPointScript := preload("res://tools/spawn_point.gd")
const SpawnerScript := preload("res://tools/weapon_spawner.gd")
const VehicleSpawnerScript := preload("res://tools/vehicle_spawner.gd")
const HealthPackScript := preload("res://tools/health_pack.gd")
const BarrelScript := preload("res://tools/barrel.gd")
const DECIMALS := 0.001
## Rotations are written in radians to this step: 10 micrometres of error
## at 1 m from a box's centre.
const ANGLE_DECIMALS := 0.00001

## What a node in a map scene becomes in the map file.
enum Kind { NONE, BOX, SPAWN, WEAPON, VEHICLE, HEALTH, BARREL }


static func kind_of(node: Node) -> Kind:
	if box_size(node) != Vector3.ZERO:
		return Kind.BOX
	if node.get_script() == SpawnerScript:
		return Kind.WEAPON
	if node.get_script() == VehicleSpawnerScript:
		return Kind.VEHICLE
	if node.get_script() == HealthPackScript:
		return Kind.HEALTH
	if node.get_script() == BarrelScript:
		return Kind.BARREL
	if node.get_script() == SpawnPointScript or (node is Marker3D and node.get_script() == null and node.name.begins_with("Spawn")):
		return Kind.SPAWN
	return Kind.NONE


## The box's size before its transform, or zero if the node isn't a box.
static func box_size(node: Node) -> Vector3:
	if node is CSGBox3D:
		return node.size
	if node is MeshInstance3D and node.mesh is BoxMesh:
		return node.mesh.size
	return Vector3.ZERO


## The colour a box is drawn in, from its material, or transparent black
## if it has none and the game should use its default.
static func box_colour(node: Node) -> Color:
	var mat: Material = null
	if node is CSGBox3D:
		mat = node.material
	elif node is MeshInstance3D:
		mat = node.material_override
		if mat == null and node.mesh is BoxMesh:
			mat = node.mesh.material
	if mat is BaseMaterial3D:
		var c: Color = mat.albedo_color
		c.a = 1.0
		return c
	return Color(0, 0, 0, 0)


## Writes the map for the scene under `root` to the file `out`, an absolute
## path. `source`, the scene's path, goes in a comment at the top. Returns
## {"ok": bool, "message": String}: what it wrote, or why it didn't.
static func write(root: Node, out: String, source: String) -> Dictionary:
	var boxes: Array[Dictionary] = []  # {aabb: AABB in the scene, size, centre, angles: (yaw, pitch, roll), colour}
	var spawns: Array[Dictionary] = []  # {transform: Transform3D, team: String}, team "" for any
	var weapons: Array[Dictionary] = []  # {pos: Vector3, name: String}, name "" for random
	var vehicles: Array[Dictionary] = []  # {transform: Transform3D, name: String}
	var health_packs: Array[Vector3] = []
	var barrels: Array[Vector3] = []
	var errors: Array[String] = []
	_collect(root, boxes, spawns, weapons, vehicles, health_packs, barrels, errors)
	if boxes.is_empty():
		errors.append("no boxes")
	if spawns.is_empty():
		errors.append("no Spawn markers")
	if not errors.is_empty():
		return {"ok": false, "message": "\n".join(errors)}

	var extent: AABB = boxes[0].aabb
	var rotated := 0
	var coloured := 0
	for b in boxes:
		extent = extent.merge(b.aabb)
	var lines: Array[String] = [
		"lansgibbing-map 1",
		"# Exported from %s. Edit the scene and re-export rather than editing this file." % source,
		"name %s" % out.get_file().get_basename(),
		"bounds %s" % _nums([extent.position.x, extent.position.z, extent.end.x, extent.end.z]),
	]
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
		lines.append(line)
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

	var f := FileAccess.open(out, FileAccess.WRITE)
	if f == null:
		return {"ok": false, "message": "can't write %s: %s" % [out, error_string(FileAccess.get_open_error())]}
	f.store_string("\n".join(lines) + "\n")
	f.close()
	return {"ok": true, "message": "wrote %s: %d boxes (%d rotated, %d coloured), %d spawns, %d weapon spawners, %d vehicle spawners, %d health packs, %d barrels" % [
		out, boxes.size(), rotated, coloured, spawns.size(), weapons.size(), vehicles.size(), health_packs.size(), barrels.size()]}


static func _collect(node: Node, boxes: Array[Dictionary], spawns: Array[Dictionary], weapons: Array[Dictionary], vehicles: Array[Dictionary], health_packs: Array[Vector3], barrels: Array[Vector3], errors: Array[String]) -> void:
	match kind_of(node):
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
				boxes.append({"aabb": aabb, "size": aabb.size, "centre": aabb.get_center(), "angles": Vector3.ZERO, "colour": box_colour(node)})
			else:
				var e := turn.get_euler()
				boxes.append({"aabb": aabb, "size": size * scale, "centre": t.origin, "angles": Vector3(e.y, e.x, e.z), "colour": box_colour(node)})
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
		_collect(child, boxes, spawns, weapons, vehicles, health_packs, barrels, errors)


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
