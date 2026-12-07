# Exports a Godot map scene to the text format the server loads (see
# protocol/PROTOCOL.md):
#   godot --headless --path client --script res://tools/export_map.gd -- SCENE OUT
# e.g.  ... -- res://maps_src/shipment.tscn /abs/path/maps/shipment.map
#
# tools/map_export.gd does the work and lists the scene rules. The editor's
# Map tab runs the same code when a map scene is saved.
extends SceneTree

const MapExport := preload("res://tools/map_export.gd")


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
	var result := MapExport.write(scene, args[1], args[0])
	scene.free()
	if not result.ok:
		_fail(result.message)
		return
	print(result.message)
	quit(0)


func _fail(message: String) -> void:
	printerr(message)
	quit(1)
