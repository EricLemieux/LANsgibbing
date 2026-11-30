# Exports a Godot map scene to the text format the server loads (see
# protocol/PROTOCOL.md):
#   godot --headless --path client --script res://tools/export_map.gd -- SCENE OUT
# e.g.  ... -- res://maps_src/arena.tscn /abs/path/maps/arena.map
#
# Scene rules:
# - Every CSGBox3D, and every MeshInstance3D with a BoxMesh, becomes a solid
#   box. Boxes can be moved, scaled and rotated, so a tilted box makes a ramp.
#   A box turned only by quarter turns is written as an axis-aligned one,
#   which collides faster. A rotated box under a parent with uneven scale
#   comes out sheared, which the format can't describe, so that's an error.
# - Every Marker3D whose name starts with "Spawn" is a spawn point. Its Y
#   rotation is the direction players face when they spawn there.
# - Every WeaponSpawner node (tools/weapon_spawner.gd; Add Node >
#   WeaponSpawner) is a weapon spawner, for the weapon picked in its
#   inspector, or a random one.
# - Every VehicleSpawner node (tools/vehicle_spawner.gd; Add Node >
#   VehicleSpawner) is a vehicle spawner, for the kind picked in its
#   inspector. Its origin is the ground under the vehicle's centre, and the
#   vehicle faces along its Y rotation.
# - The play area is the X/Z extent of all boxes. The floor is y = 0.
# - The map name is OUT's file name without the extension.
extends SceneTree

const P := preload("res://net/protocol.gd")
const SpawnerScript := preload("res://tools/weapon_spawner.gd")
const VehicleSpawnerScript := preload("res://tools/vehicle_spawner.gd")
const DECIMALS := 0.001
## Rotations are written in radians to this step: 10 micrometres of error
## at 1 m from a box's centre.
const ANGLE_DECIMALS := 0.00001


func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() != 2:
		_fail("usage: -- SCENE OUT")
		return
	var packed := load(args[0]) as PackedScene
	if packed == null:
		_fail("can't load scene %s" % args[0])
		return
	var scene := packed.instantiate()

	var boxes: Array[Dictionary] = []  # {aabb: AABB in the scene, size, centre, angles: (yaw, pitch, roll)}
	var spawns: Array[Transform3D] = []
	var weapons: Array[Dictionary] = []  # {pos: Vector3, name: String}, name "" for random
	var vehicles: Array[Dictionary] = []  # {transform: Transform3D, name: String}
	var errors: Array[String] = []
	_collect(scene, boxes, spawns, weapons, vehicles, errors)
	scene.free()
	if boxes.is_empty():
		errors.append("no boxes")
	if spawns.is_empty():
		errors.append("no Spawn markers")
	if not errors.is_empty():
		_fail("\n".join(errors))
		return

	var extent: AABB = boxes[0].aabb
	var rotated := 0
	for b in boxes:
		extent = extent.merge(b.aabb)
	var lines: Array[String] = [
		"lansgibbing-map 1",
		"# Exported from %s. Edit the scene and re-export rather than editing this file." % args[0],
		"name %s" % args[1].get_file().get_basename(),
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
		lines.append(line)
	for t in spawns:
		lines.append("spawn %s" % _nums([t.origin.x, t.origin.y, t.origin.z, t.basis.get_euler().y]))
	for w in weapons:
		var line := "weapon %s" % _nums([w.pos.x, w.pos.y, w.pos.z])
		lines.append(line if w.name.is_empty() else "%s %s" % [line, w.name])
	for v in vehicles:
		var t: Transform3D = v.transform
		lines.append("vehicle %s %s" % [_nums([t.origin.x, t.origin.y, t.origin.z, t.basis.get_euler().y]), v.name])

	var f := FileAccess.open(args[1], FileAccess.WRITE)
	if f == null:
		_fail("can't write %s: %s" % [args[1], error_string(FileAccess.get_open_error())])
		return
	f.store_string("\n".join(lines) + "\n")
	f.close()
	print("wrote %s: %d boxes (%d rotated), %d spawns, %d weapon spawners, %d vehicle spawners" % [
		args[1], boxes.size(), rotated, spawns.size(), weapons.size(), vehicles.size()])
	quit(0)


func _collect(node: Node, boxes: Array[Dictionary], spawns: Array[Transform3D], weapons: Array[Dictionary], vehicles: Array[Dictionary], errors: Array[String]) -> void:
	var size := Vector3.ZERO
	if node is CSGBox3D:
		size = node.size
	elif node is MeshInstance3D and node.mesh is BoxMesh:
		size = node.mesh.size
	if size != Vector3.ZERO:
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
			boxes.append({"aabb": aabb, "size": aabb.size, "centre": aabb.get_center(), "angles": Vector3.ZERO})
		else:
			var e := turn.get_euler()
			boxes.append({"aabb": aabb, "size": size * scale, "centre": t.origin, "angles": Vector3(e.y, e.x, e.z)})
	elif node.get_script() == SpawnerScript:
		if node.weapon != P.WEAPON_NONE and not P.WEAPONS.has(node.weapon):
			errors.append("%s: no weapon with ID %d" % [node.name, node.weapon])
		weapons.append({"pos": _scene_transform(node).origin, "name": node.weapon_name()})
	elif node.get_script() == VehicleSpawnerScript:
		if node.kind_name().is_empty():
			errors.append("%s: no vehicle kind %d" % [node.name, node.kind])
		vehicles.append({"transform": _scene_transform(node), "name": node.kind_name()})
	elif node is Marker3D and node.name.begins_with("Spawn"):
		spawns.append(_scene_transform(node))
	elif node is Marker3D and node.name.begins_with("Weapon"):
		# Weapon spawners used to be markers named for their weapon.
		errors.append("%s: a plain Marker3D isn't a weapon spawner; use a WeaponSpawner node" % node.name)
	for child in node.get_children():
		_collect(child, boxes, spawns, weapons, vehicles, errors)


## The node's transform relative to the scene root. The scene isn't in the
## tree while _initialize runs, so global_transform isn't available.
func _scene_transform(node: Node3D) -> Transform3D:
	var t := node.transform
	var parent := node.get_parent()
	while parent is Node3D:
		t = parent.transform * t
		parent = parent.get_parent()
	return t


## True if every entry of the rotation is 0 or ±1, to within ANGLE_DECIMALS:
## it only swaps and flips axes, so the box is still axis-aligned.
func _quarter_turns(b: Basis) -> bool:
	for col in [b.x, b.y, b.z]:
		for i in 3:
			if absf(col[i]) > ANGLE_DECIMALS and absf(absf(col[i]) - 1.0) > ANGLE_DECIMALS:
				return false
	return true


func _nums(values: Array, step := DECIMALS) -> String:
	var parts: Array[String] = []
	for v in values:
		var r := snappedf(v, step)
		# -0 and float noise like 1.0000001 print as plain numbers.
		parts.append(str(r + 0.0 if absf(r) > step / 2 else 0.0))
	return " ".join(parts)


func _fail(message: String) -> void:
	printerr(message)
	quit(1)
