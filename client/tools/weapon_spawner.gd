@tool
class_name WeaponSpawner
extends Marker3D
## A weapon spawner for map scenes. Add one from the Map tab's palette or
## with Add Node > WeaponSpawner, put it where the weapon should lie (its
## origin is the bottom of the pad), and pick the weapon in the inspector.
## tools/map_export.gd writes it as a `weapon` line. The editor shows the
## choice above the marker.

const P := preload("res://net/protocol.gd")

## A weapon ID from protocol.gd, or P.WEAPON_NONE for a random one each
## time the spawner fills. The inspector shows it as a dropdown.
@export var weapon := P.WEAPON_NONE:
	set(value):
		weapon = value
		_update_label()

var _label: Label3D


func _ready() -> void:
	if not Engine.is_editor_hint():
		return
	_label = Label3D.new()
	_label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	_label.position.y = 0.8
	# Internal and unowned, so it's never saved into the scene.
	add_child(_label, false, INTERNAL_MODE_BACK)
	_update_label()


## Builds the dropdown from the weapon table, so new weapons show up in it.
func _validate_property(property: Dictionary) -> void:
	if property.name != "weapon":
		return
	var choices := PackedStringArray(["Random:%d" % P.WEAPON_NONE])
	for id in P.WEAPONS:
		choices.append("%s:%d" % [P.WEAPONS[id].name.capitalize(), id])
	property.hint = PROPERTY_HINT_ENUM
	property.hint_string = ",".join(choices)


## The name `weapon` lines in map files use, or "" for random.
func weapon_name() -> String:
	return P.WEAPONS[weapon].name if P.WEAPONS.has(weapon) else ""


func _update_label() -> void:
	if _label != null:
		var text := weapon_name()
		_label.text = text if not text.is_empty() else "random weapon"
