@tool
class_name SpawnPoint
extends Marker3D
## A spawn point for map scenes. Add one from the Map tab's palette or with
## Add Node > SpawnPoint, and turn it to face where players should look.
## Pick a team in the inspector to keep it for that team in team modes; with
## none, anyone can spawn there. Free for all keeps it for modes without
## teams, and once a map has one, those modes spawn only at such spawns.
## tools/map_export.gd writes it as a `spawn` line. A plain Marker3D named Spawn* is a spawn for any team too. The
## editor shows the team above the marker.

const P := preload("res://net/protocol.gd")

## A team ID from protocol.gd's TEAMS, -1 for any team, or P.SPAWN_FFA for
## modes without teams. The inspector shows it as a dropdown.
@export var team := -1:
	set(value):
		team = value
		_update_label()

var _label: Label3D


func _ready() -> void:
	_update_label()


## Builds the dropdown from the team table, so new teams show up in it.
func _validate_property(property: Dictionary) -> void:
	if property.name != "team":
		return
	var choices := PackedStringArray(["Any:-1", "Free for all:%d" % P.SPAWN_FFA])
	for id in P.TEAMS.size():
		choices.append("%s:%d" % [P.TEAMS[id].name.capitalize(), id])
	property.hint = PROPERTY_HINT_ENUM
	property.hint_string = ",".join(choices)


## The name `spawn` lines in map files use, or "" for any team.
func team_name() -> String:
	if team == P.SPAWN_FFA:
		return "ffa"
	return P.TEAMS[team].name if team >= 0 and team < P.TEAMS.size() else ""


## Made here rather than in _ready, since the Map tab can give a plain
## marker this script after it's in the tree.
func _update_label() -> void:
	if not Engine.is_editor_hint() or not is_inside_tree():
		return
	if _label == null:
		_label = Label3D.new()
		_label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		_label.position.y = 2.2
		# Internal and unowned, so it's never saved into the scene.
		add_child(_label, false, INTERNAL_MODE_BACK)
	var text := team_name()
	_label.text = "free for all" if team == P.SPAWN_FFA else "%s team" % text if not text.is_empty() else ""
	_label.modulate = Color.WHITE
	if team >= 0 and not text.is_empty():
		_label.modulate = Color.hex(P.TEAMS[team].colour << 8 | 0xff)
