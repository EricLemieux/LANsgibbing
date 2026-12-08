extends Node3D
## The game mode's objectives as drawn: capture the flag's bases and flags,
## conquest's points, and a marker over turkey hunt's turkey. Each mode only
## draws its own; the others' stay hidden, since every map can have them
## all. Walking a map alone (mode "walk") shows every flag and point at
## rest, so a map maker can see where they are. Labels show through walls,
## so a flag, a point or the turkey can be found from anywhere.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## What turkey hunt's marker and a neutral point are drawn in.
const TURKEY_COLOUR := Color(1.0, 0.55, 0.1)
const NEUTRAL := Color(0.75, 0.75, 0.75)
## A carried flag rides this high above its carrier's feet, so it shows
## over their head.
const CARRIED_LIFT := 0.6
const POINT_NAMES := "ABCDEFGH"

## Where a player is drawn now, by ID: a Vector3, or null while they
## aren't. main.gd sets it.
var locate: Callable

var _turkey := -1
var _flags: Array = []
var _points: Array = []
## Per map flag: [pad at the base, the flag].
var _flag_nodes: Array = []
## Per map point: [pad, label].
var _point_nodes: Array = []
var _turkey_marker: Label3D


func _ready() -> void:
	Net.objectives.connect(_on_objectives)
	Net.disconnected.connect(clear)


## Drops everything, then draws `map`'s objectives for `mode`, at rest until
## the first snapshot says where they are.
func build(map, mode: String) -> void:
	clear()
	if mode == "capture-the-flag" or mode == "walk":
		for base in map.flags:
			var colour := Models.colour(P.TEAMS[base.team].colour)
			var pad := Models.pad(P.FLAG_RADIUS, colour)
			pad.position = base.pos
			add_child(pad)
			var flag := Models.flag(colour)
			flag.position = base.pos
			flag.add_child(_label("%s flag" % P.TEAMS[base.team].name, colour, Models.FLAG_HEIGHT + 0.4))
			add_child(flag)
			_flag_nodes.append([pad, flag])
			_flags.append({"carrier": -1, "home": true, "pos": base.pos})
	if mode == "conquest" or mode == "walk":
		for i in map.points.size():
			var pad := Models.pad(P.POINT_RADIUS, NEUTRAL)
			pad.position = map.points[i]
			add_child(pad)
			var label := _label(POINT_NAMES[i], NEUTRAL, 3.0)
			label.font_size = 64
			pad.add_child(label)
			_point_nodes.append([pad, label])
			_points.append({"owner": -1, "capturer": -1, "progress": 0.0})
	if mode == "turkey-hunt":
		_turkey_marker = _label("turkey", TURKEY_COLOUR, 0.0)
		_turkey_marker.font_size = 48
		_turkey_marker.visible = false
		add_child(_turkey_marker)


func clear() -> void:
	for child in get_children():
		child.queue_free()
	_flag_nodes.clear()
	_point_nodes.clear()
	_flags.clear()
	_points.clear()
	_turkey_marker = null
	_turkey = -1


func _on_objectives(turkey: int, flags: Array, points: Array) -> void:
	_turkey = turkey
	if flags.size() == _flag_nodes.size():
		_flags = flags
	if points.size() == _point_nodes.size():
		_points = points


func _process(_delta: float) -> void:
	for i in _flag_nodes.size():
		var flag: Node3D = _flag_nodes[i][1]
		var state: Dictionary = _flags[i]
		var at = state.pos
		if state.carrier >= 0:
			# Our own is out of sight in first person, and the HUD says we have it.
			var mine: bool = state.carrier == Net.player_id and not Net.spectating
			at = null if mine or not locate.is_valid() else locate.call(state.carrier)
			if at != null:
				at += Vector3.UP * CARRIED_LIFT
		flag.visible = at != null
		if at != null:
			flag.position = at
	for i in _point_nodes.size():
		var pad: Node3D = _point_nodes[i][0]
		var label: Label3D = _point_nodes[i][1]
		var state: Dictionary = _points[i]
		var colour := _team_colour(state.owner)
		pad.get_meta("paint").albedo_color = Color(colour, 0.35)
		label.text = POINT_NAMES[i]
		label.modulate = colour
		if state.capturer >= 0 and state.progress > 0.0:
			label.text += " %d%%" % roundi(state.progress * 100)
			label.modulate = _team_colour(state.capturer).lerp(colour, 0.3)
	if _turkey_marker != null:
		var at = null
		if _turkey >= 0 and (_turkey != Net.player_id or Net.spectating) and locate.is_valid():
			at = locate.call(_turkey)
		_turkey_marker.visible = at != null
		if at != null:
			_turkey_marker.position = at + Vector3.UP * (P.PLAYER_HEIGHT + 0.9)


func _team_colour(team: int) -> Color:
	return NEUTRAL if team < 0 else Models.colour(P.TEAMS[team].colour)


## A name tag `height` above its parent's origin that shows through walls.
func _label(text: String, colour: Color, height: float) -> Label3D:
	var label := Label3D.new()
	label.text = text.to_upper()
	label.modulate = colour
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.no_depth_test = true
	label.fixed_size = true
	label.pixel_size = 0.002
	label.font_size = 32
	label.outline_size = 8
	label.position.y = height
	return label
