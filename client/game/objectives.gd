extends Node3D
## The game mode's objectives as drawn: capture the flag's bases and flags,
## conquest's points, and a marker over turkey hunt's turkey. Each mode only
## draws its own; the others' stay hidden, since every map can have them
## all. Walking a map alone (mode "walk") shows every flag and point at
## rest, so a map maker can see where they are. Markers (a small arrow,
## and a point's letter) show through walls, so a flag, a point or the
## turkey can be found from anywhere. They're kept small: the HUD says how
## things stand.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
const UiTheme := preload("res://game/ui_theme.gd")
## What turkey hunt's marker and a neutral point are drawn in.
const TURKEY_COLOUR := Color(1.0, 0.55, 0.1)
const NEUTRAL := Color(0.75, 0.75, 0.75)
## A carried flag rides this high above its carrier's feet, so it shows
## over their head.
const CARRIED_LIFT := 0.6
const POINT_NAMES := "ABCDEFGH"
## On screen, whatever the distance (px).
const ARROW_SIZE := 22
const CAPTION_SIZE := 14
const LETTER_SIZE := 36
## Metres per font pixel at a unit's distance, unzoomed. Zooming in shrinks
## it to match, so markers keep their size on screen through a scope.
const PIXEL_SIZE := 0.002

## Where a player is drawn now, by ID: a Vector3, or null while they
## aren't. main.gd sets it.
var locate: Callable

var _turkey := -1
var _flags: Array = []
var _points: Array = []
## Per map flag: [pad at the base, the flag].
var _flag_nodes: Array = []
## Per map point: [pad, letter, progress caption].
var _point_nodes: Array = []
var _turkey_marker: Node3D
## Every marker label, to scale with the camera's zoom.
var _labels: Array[Label3D] = []
var _pixel_size := PIXEL_SIZE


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
			var arrow := _arrow(colour, "")
			arrow.position.y = Models.FLAG_HEIGHT + 0.4
			flag.add_child(arrow)
			add_child(flag)
			_flag_nodes.append([pad, flag])
			_flags.append({"carrier": -1, "home": true, "pos": base.pos})
	if mode == "conquest" or mode == "walk":
		for i in map.points.size():
			var pad := Models.pad(P.POINT_RADIUS, NEUTRAL)
			pad.position = map.points[i]
			add_child(pad)
			var label := _label(POINT_NAMES[i], NEUTRAL, LETTER_SIZE)
			label.position.y = 2.5
			pad.add_child(label)
			var caption := _label("", NEUTRAL, CAPTION_SIZE)
			caption.offset.y = -LETTER_SIZE * 0.8
			label.add_child(caption)
			_point_nodes.append([pad, label, caption])
			_points.append({"owner": -1, "capturer": -1, "progress": 0.0})
	if mode == "turkey-hunt":
		_turkey_marker = _arrow(TURKEY_COLOUR, "turkey")
		_turkey_marker.visible = false
		add_child(_turkey_marker)


func clear() -> void:
	for child in get_children():
		child.queue_free()
	_flag_nodes.clear()
	_point_nodes.clear()
	_labels.clear()
	_pixel_size = PIXEL_SIZE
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
	var camera := get_viewport().get_camera_3d()
	var pixel_size := PIXEL_SIZE
	if camera != null and camera.has_method("look_scale"):
		pixel_size *= camera.look_scale()
	if pixel_size != _pixel_size:
		_pixel_size = pixel_size
		for label in _labels:
			label.pixel_size = pixel_size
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
		var caption: Label3D = _point_nodes[i][2]
		var state: Dictionary = _points[i]
		var colour := _team_colour(state.owner)
		pad.get_meta("paint").albedo_color = Color(colour, 0.35)
		# Lighter than the pad, so it reads over it.
		label.modulate = colour.lightened(0.3)
		var taking: bool = state.capturer >= 0 and state.progress > 0.0
		caption.visible = taking
		if taking:
			caption.text = "%d%%" % roundi(state.progress * 100)
			caption.modulate = _team_colour(state.capturer).lightened(0.3)
	if _turkey_marker != null:
		var at = null
		if _turkey >= 0 and (_turkey != Net.player_id or Net.spectating) and locate.is_valid():
			at = locate.call(_turkey)
		_turkey_marker.visible = at != null
		if at != null:
			_turkey_marker.position = at + Vector3.UP * (P.PLAYER_HEIGHT + 0.7)


func _team_colour(team: int) -> Color:
	return NEUTRAL if team < 0 else Models.colour(P.TEAMS[team].colour)


## A small arrow pointing down at whatever it's over, with `caption` (if
## any) over the arrow.
func _arrow(colour: Color, caption: String) -> Label3D:
	var arrow := _label("▼", colour, ARROW_SIZE)
	if not caption.is_empty():
		var above := _label(caption, colour, CAPTION_SIZE)
		above.offset.y = ARROW_SIZE * 0.9
		arrow.add_child(above)
	return arrow


## A label that stays `size` pixels tall at any distance and shows through
## walls.
func _label(text: String, colour: Color, size: int) -> Label3D:
	var label := Label3D.new()
	label.text = text.to_upper()
	label.font = UiTheme.mono()
	label.modulate = colour
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.no_depth_test = true
	label.fixed_size = true
	label.pixel_size = _pixel_size
	label.font_size = size
	label.outline_size = 6
	label.outline_modulate = Color(UiTheme.BG, 0.8)
	_labels.append(label)
	return label
