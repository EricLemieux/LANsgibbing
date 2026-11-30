@tool
class_name VehicleSpawner
extends Marker3D
## A vehicle spawner for map scenes. Add one from the Map tab's palette or
## with Add Node > VehicleSpawner, put its origin on the ground under where
## the vehicle's centre should be, turn it about Y to face the vehicle where
## it should point (-Z forward), and pick the kind in the inspector.
## tools/map_export.gd writes it as a `vehicle` line. The editor shows the
## vehicle's outline.

const P := preload("res://net/protocol.gd")

## A vehicle kind from protocol.gd. The inspector shows it as a dropdown.
@export var kind := P.VEHICLE_CAR:
	set(value):
		kind = value
		_update_outline()

var _outline: Node3D


func _ready() -> void:
	if not Engine.is_editor_hint():
		return
	_outline = Node3D.new()
	# Internal and unowned, so it's never saved into the scene.
	add_child(_outline, false, INTERNAL_MODE_BACK)
	_update_outline()


## Builds the dropdown from the vehicle table, so new kinds show up in it.
func _validate_property(property: Dictionary) -> void:
	if property.name != "kind":
		return
	var choices := PackedStringArray()
	for k in P.VEHICLES:
		choices.append("%s:%d" % [P.VEHICLES[k].name.capitalize(), k])
	property.hint = PROPERTY_HINT_ENUM
	property.hint_string = ",".join(choices)


## The name `vehicle` lines in map files use.
func kind_name() -> String:
	return P.VEHICLES[kind].name if P.VEHICLES.has(kind) else ""


func _update_outline() -> void:
	if _outline == null:
		return
	for child in _outline.get_children():
		child.queue_free()
	if not P.VEHICLES.has(kind):
		return
	var stats: Dictionary = P.VEHICLES[kind]
	var mat := StandardMaterial3D.new()
	mat.albedo_color = Color(0.5, 0.5, 0.5, 0.5)
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	for b in stats.boxes:
		var mesh := BoxMesh.new()
		mesh.size = b[1] * 2
		var box := MeshInstance3D.new()
		box.mesh = mesh
		box.material_override = mat
		box.position = b[0] + Vector3.UP * stats.ride_height
		_outline.add_child(box)
	var label := Label3D.new()
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.text = stats.name
	label.position.y = stats.ride_height + 2.0
	_outline.add_child(label)
