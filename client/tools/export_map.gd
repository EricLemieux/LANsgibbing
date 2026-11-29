# Exports a Godot map scene to the text format the server loads (see
# protocol/PROTOCOL.md):
#   godot --headless --path client --script res://tools/export_map.gd -- SCENE OUT
# e.g.  ... -- res://maps_src/arena.tscn /abs/path/maps/arena.map
#
# Scene rules:
# - Every CSGBox3D, and every MeshInstance3D with a BoxMesh, becomes a solid
#   box. Boxes can be moved and scaled but not rotated; collision is
#   axis-aligned only.
# - Every Marker3D whose name starts with "Spawn" is a spawn point. Its Y
#   rotation is the direction players face when they spawn there.
# - The play area is the X/Z extent of all boxes. The floor is y = 0.
# - The map name is OUT's file name without the extension.
extends SceneTree

const DECIMALS := 0.001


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

	var boxes: Array[AABB] = []
	var spawns: Array[Transform3D] = []
	var errors: Array[String] = []
	_collect(scene, boxes, spawns, errors)
	scene.free()
	if boxes.is_empty():
		errors.append("no boxes")
	if spawns.is_empty():
		errors.append("no Spawn markers")
	if not errors.is_empty():
		_fail("\n".join(errors))
		return

	var extent := boxes[0]
	for b in boxes:
		extent = extent.merge(b)
	var lines: Array[String] = [
		"lan-fps-map 1",
		"# Exported from %s. Edit the scene and re-export rather than editing this file." % args[0],
		"name %s" % args[1].get_file().get_basename(),
		"bounds %s" % _nums([extent.position.x, extent.position.z, extent.end.x, extent.end.z]),
	]
	for b in boxes:
		lines.append("box %s" % _nums([b.position.x, b.position.y, b.position.z, b.end.x, b.end.y, b.end.z]))
	for t in spawns:
		lines.append("spawn %s" % _nums([t.origin.x, t.origin.y, t.origin.z, t.basis.get_euler().y]))

	var f := FileAccess.open(args[1], FileAccess.WRITE)
	if f == null:
		_fail("can't write %s: %s" % [args[1], error_string(FileAccess.get_open_error())])
		return
	f.store_string("\n".join(lines) + "\n")
	f.close()
	print("wrote %s: %d boxes, %d spawns" % [args[1], boxes.size(), spawns.size()])
	quit(0)


func _collect(node: Node, boxes: Array[AABB], spawns: Array[Transform3D], errors: Array[String]) -> void:
	var size := Vector3.ZERO
	if node is CSGBox3D:
		size = node.size
	elif node is MeshInstance3D and node.mesh is BoxMesh:
		size = node.mesh.size
	if size != Vector3.ZERO:
		var t := _scene_transform(node)
		var scale := t.basis.get_scale()
		if not t.basis.orthonormalized().is_equal_approx(Basis.IDENTITY):
			errors.append("%s is rotated; boxes must be axis-aligned" % node.name)
		var full := size * scale
		boxes.append(AABB(t.origin - full / 2, full))
	elif node is Marker3D and node.name.begins_with("Spawn"):
		spawns.append(_scene_transform(node))
	for child in node.get_children():
		_collect(child, boxes, spawns, errors)


## The node's transform relative to the scene root. The scene isn't in the
## tree while _initialize runs, so global_transform isn't available.
func _scene_transform(node: Node3D) -> Transform3D:
	var t := node.transform
	var parent := node.get_parent()
	while parent is Node3D:
		t = parent.transform * t
		parent = parent.get_parent()
	return t


func _nums(values: Array) -> String:
	var parts: Array[String] = []
	for v in values:
		var r := snappedf(v, DECIMALS)
		# -0 and float noise like 1.0000001 print as plain numbers.
		parts.append(str(r + 0.0 if absf(r) > DECIMALS / 2 else 0.0))
	return " ".join(parts)


func _fail(message: String) -> void:
	printerr(message)
	quit(1)
