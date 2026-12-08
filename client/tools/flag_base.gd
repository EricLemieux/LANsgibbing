@tool
class_name FlagBase
extends Marker3D
## A capture-the-flag base for map scenes. Add one from the Map tab's palette
## or with Add Node > FlagBase, put its origin where the flag should stand,
## on the floor or a block's top, and pick its team in the inspector. A map
## has at most one per team, and capture the flag needs one for each.
## tools/map_export.gd writes it as a `flag` line; other modes leave it out.
## The editor shows the flag players see in its team's colour
## (client/game/models.gd builds it for the game).

const P := preload("res://net/protocol.gd")
const HEIGHT := 2.2

## A team ID from protocol.gd's TEAMS. The inspector shows it as a dropdown.
@export var team := 0:
	set(value):
		team = value
		_build()

var _shown: Node3D


## Builds the dropdown from the team table, so new teams show up in it.
func _validate_property(property: Dictionary) -> void:
	if property.name != "team":
		return
	var choices := PackedStringArray()
	for id in P.TEAMS.size():
		choices.append("%s:%d" % [P.TEAMS[id].name.capitalize(), id])
	property.hint = PROPERTY_HINT_ENUM
	property.hint_string = ",".join(choices)


## The name `flag` lines in map files use, or "" for no such team.
func team_name() -> String:
	return P.TEAMS[team].name if team >= 0 and team < P.TEAMS.size() else ""


func _ready() -> void:
	_build()


## Made here rather than only in _ready, since the team can change.
func _build() -> void:
	if not Engine.is_editor_hint() or not is_inside_tree():
		return
	if _shown != null:
		_shown.queue_free()
	_shown = Node3D.new()
	var colour := Color.hex(P.TEAMS[team].colour << 8 | 0xff) if not team_name().is_empty() else Color.WHITE
	var pole := CylinderMesh.new()
	pole.top_radius = 0.04
	pole.bottom_radius = 0.04
	pole.height = HEIGHT
	var pole_node := MeshInstance3D.new()
	pole_node.mesh = pole
	pole_node.position.y = HEIGHT / 2
	_shown.add_child(pole_node)
	var cloth := BoxMesh.new()
	cloth.size = Vector3(0.8, 0.55, 0.03)
	var mat := StandardMaterial3D.new()
	mat.albedo_color = colour
	cloth.material = mat
	var cloth_node := MeshInstance3D.new()
	cloth_node.mesh = cloth
	cloth_node.position = Vector3(0.45, HEIGHT - 0.35, 0.0)
	_shown.add_child(cloth_node)
	var label := Label3D.new()
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.position.y = HEIGHT + 0.4
	label.text = "%s flag" % team_name()
	label.modulate = colour
	_shown.add_child(label)
	# Internal and unowned, so it's never saved into the scene.
	add_child(_shown, false, INTERNAL_MODE_BACK)
