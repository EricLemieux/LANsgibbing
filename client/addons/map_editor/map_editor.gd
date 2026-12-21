@tool
extends VBoxContainer
## The Map tab: a simpler editor for the map scenes in res://maps_src/. The
## palette on the left adds blocks, ramps, spawns, health packs, barrels,
## capture-the-flag bases, conquest points and
## weapon and vehicle spawners where the view is looking. The view (map_view.gd) selects,
## moves, turns and resizes them. The panel on the right edits the numbers a
## map file keeps (a spawn's team among them), whether blocks are decoration
## (drawn, but nothing collides with them), and blocks' colours, picked freely or from the map's
## palette (kept on the scene root, see PALETTE). Changing a palette colour
## changes the blocks that have it too. Saving a map scene writes maps/NAME.map with
## tools/map_export.gd. Walk plays the map as it stands, alone and with no
## server (game/walk.gd). For anything else, the 3D tab edits the same scene
## and selection.
##
## Blueprints are scenes in BLUEPRINTS that any map can use: a building, a
## crate stack. Saving the selection as one puts a copy of it in the
## selection's place. A copy is an instance of the blueprint's scene, so it
## moves as one node, and changing the blueprint changes every copy. Saving a
## blueprint re-exports the maps that use it. Unlinking a copy makes its
## blocks the map's own.

const MapView := preload("res://addons/map_editor/map_view.gd")
const MapExport := preload("res://tools/map_export.gd")
const P := preload("res://net/protocol.gd")
const SpawnPoint := preload("res://tools/spawn_point.gd")
const WeaponSpawner := preload("res://tools/weapon_spawner.gd")
const VehicleSpawner := preload("res://tools/vehicle_spawner.gd")
const HealthPack := preload("res://tools/health_pack.gd")
const Barrel := preload("res://tools/barrel.gd")
const FlagBase := preload("res://tools/flag_base.gd")
const ControlPoint := preload("res://tools/control_point.gd")
const Models := preload("res://game/models.gd")
const MAPS_SRC := "res://maps_src/"
## The Walk button exports the open scene to WALK_MAP and plays WALK_SCENE
## on it, starting where WALK_START says. See game/walk.gd.
const WALK_SCENE := "res://game/walk.tscn"
const WALK_MAP := "user://walk.map"
const WALK_START := "user://walk.cfg"
## Inside MAPS_SRC, so the Map tab edits blueprints too and exports leave
## them out, like map scenes.
const BLUEPRINTS := "res://maps_src/blueprints/"
## What the server accepts in a map's `name` line.
const NAME_PATTERN := "^[A-Za-z0-9_-]{1,32}$"
## A ramp rises 2 m over 6 m, like those on the ramps map.
const RAMP_SIZE := Vector3(4, 0.4, 6.3245554)
const RAMP_PITCH := 0.32175055  # atan(1 / 3)
## A wedge rises as far as a ramp, but is solid down to the floor: length
## (along the slope), height, width.
const WEDGE_SIZE := Vector3(6, 2, 4)
const PILLAR_RADIUS := 0.5
const PILLAR_HEIGHT := 3.0
const PILLAR_SIDES := 8
## The scene root's metadata entry for the map's palette: a
## PackedColorArray of colours to give blocks, so a map keeps to a few. Only
## the editor uses it; the map file has each block's own colour.
const PALETTE := "palette"
## What the Decoration checkbox applies to: blocks, hulls, and groups and
## blueprint copies, for every block inside.
const DECOR_KINDS := [MapExport.Kind.BOX, MapExport.Kind.HULL, MapExport.Kind.NONE]
const HINT := "Click selects, Shift+click adds. Drag a node to slide it. Middle drag orbits, Shift pans. Hold right and press WASD to fly. F frames."

var undo: EditorUndoRedoManager

var _root: Node3D
var _view: MapView
var _main: Control
var _start: Control
var _maps: VBoxContainer
var _new_name: LineEdit
var _new_error: Label
var _status: Label
var _props: VBoxContainer
## The node the property panel shows, if any.
var _props_node: Node3D
## Read _props_node into the property panel's fields.
var _updaters: Array[Callable] = []
var _tool_buttons: Array[Button] = []
var _local_button: Button
var _snap_button: Button
var _top_button: Button
var _snap_step: EditorSpinSlider
var _angle_step: EditorSpinSlider
var _export_on_save: CheckBox
var _blueprints: VBoxContainer
var _blueprint_name: LineEdit


func _ready() -> void:
	size_flags_vertical = SIZE_EXPAND_FILL
	_view = MapView.new()
	_view.undo = undo
	_view.size_flags_horizontal = SIZE_EXPAND_FILL
	_view.size_flags_vertical = SIZE_EXPAND_FILL
	_view.options_changed.connect(_sync_toolbar)
	_view.duplicate_requested.connect(_duplicate)
	_view.delete_requested.connect(_delete)
	_view.transformed.connect(_update_props)

	_main = VBoxContainer.new()
	_main.size_flags_vertical = SIZE_EXPAND_FILL
	add_child(_main)
	_main.add_child(_make_toolbar())
	var body := HBoxContainer.new()
	body.size_flags_vertical = SIZE_EXPAND_FILL
	_main.add_child(body)
	body.add_child(_make_palette())
	body.add_child(_view)
	var side := ScrollContainer.new()
	side.custom_minimum_size.x = 250 * EditorInterface.get_editor_scale()
	side.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_props = VBoxContainer.new()
	_props.size_flags_horizontal = SIZE_EXPAND_FILL
	side.add_child(_props)
	body.add_child(side)
	_status = Label.new()
	_status.text = HINT
	_status.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	_status.tooltip_text = HINT
	_status.mouse_filter = MOUSE_FILTER_PASS
	_main.add_child(_status)

	_start = _make_start()
	add_child(_start)
	scene_changed(EditorInterface.get_edited_scene_root())


# Called by plugin.gd

func scene_changed(root: Node) -> void:
	_root = root if _is_map(root) else null
	_main.visible = _root != null
	_start.visible = _root == null
	_view.set_root(_root)
	_rebuild_props()
	_list_maps()
	_list_blueprints()


func selection_changed() -> void:
	_view.refresh()
	_rebuild_props()


## After every commit, undo and redo in the scene's history, from here or
## anywhere else in the editor.
func history_changed() -> void:
	_view.refresh()
	_update_props()


## Exports a map scene when it's saved, unless that's turned off.
func scene_saved(path: String) -> void:
	var current := EditorInterface.get_edited_scene_root()
	if current != null and path == current.scene_file_path and _is_map(current) != (_root != null):
		# Saving an untitled scene into maps_src makes it a map.
		scene_changed(current)
	if path.begins_with(BLUEPRINTS):
		_list_blueprints()
		if _export_on_save.button_pressed:
			_report(_export_users(path))
		return
	if not path.begins_with(MAPS_SRC) or not _export_on_save.button_pressed:
		return
	for root in EditorInterface.get_open_scene_roots():
		if root.scene_file_path == path:
			_report(_export(root))


func _is_map(root: Node) -> bool:
	return root is Node3D and root.scene_file_path.begins_with(MAPS_SRC)


func _is_blueprint(root: Node) -> bool:
	return root != null and root.scene_file_path.begins_with(BLUEPRINTS)


# Layout

func _make_toolbar() -> Control:
	var bar := HBoxContainer.new()
	var group := ButtonGroup.new()
	for t in [["ToolSelect", "Select (Q)"], ["ToolMove", "Move (W)"], ["ToolRotate", "Rotate (E)"], ["ToolScale", "Resize blocks (R). Alt+drag moves both faces."]]:
		var b := _icon_button(t[0], t[1])
		b.toggle_mode = true
		b.button_group = group
		var index := _tool_buttons.size()
		b.pressed.connect(func() -> void: _view.tool = index)
		_tool_buttons.append(b)
		bar.add_child(b)
	bar.add_child(VSeparator.new())
	_local_button = _icon_button("Object", "Use the selected node's own axes (T)")
	_local_button.toggle_mode = true
	_local_button.toggled.connect(func(on: bool) -> void: _view.local_space = on)
	bar.add_child(_local_button)
	_snap_button = _icon_button("Snap", "Snap moves, turns and resizes (Y). Ctrl while dragging flips it.")
	_snap_button.toggle_mode = true
	_snap_button.toggled.connect(func(on: bool) -> void: _view.snap = on)
	bar.add_child(_snap_button)
	_snap_step = _spin("", 0.01, " m", 0.01, 100)
	_snap_step.tooltip_text = "Grid step for moves and resizes"
	_snap_step.value_changed.connect(func(v: float) -> void: _view.snap_step = v)
	bar.add_child(_snap_step)
	_angle_step = _spin("", 1, "°", 1, 180)
	_angle_step.tooltip_text = "Angle step for turns"
	_angle_step.value_changed.connect(func(v: float) -> void: _view.angle_step = v)
	bar.add_child(_angle_step)
	bar.add_child(VSeparator.new())
	_top_button = _icon_button("Camera3D", "Top view, looking straight down (Keypad 7)")
	_top_button.text = "Top"
	_top_button.toggle_mode = true
	_top_button.toggled.connect(func(on: bool) -> void: _view.top_view = on)
	bar.add_child(_top_button)
	var frame := _icon_button("Zoom", "Frame the selection (F), or the whole map (Shift+F)")
	frame.text = "Frame"
	frame.pressed.connect(func() -> void: _view.frame(Input.is_key_pressed(KEY_SHIFT)))
	bar.add_child(frame)

	var spacer := Control.new()
	spacer.size_flags_horizontal = SIZE_EXPAND_FILL
	bar.add_child(spacer)
	_export_on_save = CheckBox.new()
	_export_on_save.text = "Export on save"
	_export_on_save.tooltip_text = "Write maps/NAME.map each time this map scene is saved, and each map that uses a blueprint when it's saved"
	var settings := EditorInterface.get_editor_settings()
	_export_on_save.button_pressed = settings.get_project_metadata("map_editor", "export_on_save", true)
	_export_on_save.toggled.connect(func(on: bool) -> void: settings.set_project_metadata("map_editor", "export_on_save", on))
	bar.add_child(_export_on_save)
	var export := _icon_button("Save", "Write maps/NAME.map now, or for a blueprint, every map that uses it")
	export.text = "Export"
	export.pressed.connect(func() -> void:
		_report(_export_users(_root.scene_file_path) if _is_blueprint(_root) else _export(_root)))
	bar.add_child(export)
	var walk := _icon_button("Play", "Walk this map alone, with no server, from the surface in the middle of the view. Unsaved changes count.")
	walk.text = "Walk"
	walk.pressed.connect(_walk)
	bar.add_child(walk)
	var to_3d := _icon_button("Node3D", "Edit this scene in the 3D tab, with the same selection")
	to_3d.text = "3D tab"
	to_3d.pressed.connect(func() -> void: EditorInterface.set_main_screen_editor("3D"))
	bar.add_child(to_3d)

	_snap_step.set_value_no_signal(_view.snap_step)
	_angle_step.set_value_no_signal(_view.angle_step)
	_sync_toolbar()
	return bar


## Shows the view's options after a shortcut changes one.
func _sync_toolbar() -> void:
	for i in _tool_buttons.size():
		_tool_buttons[i].set_pressed_no_signal(i == _view.tool)
	_local_button.set_pressed_no_signal(_view.local_space)
	_snap_button.set_pressed_no_signal(_view.snap)
	_top_button.set_pressed_no_signal(_view.top_view)


func _make_palette() -> Control:
	var scroll := ScrollContainer.new()
	scroll.custom_minimum_size.x = 150 * EditorInterface.get_editor_scale()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	var list := VBoxContainer.new()
	list.size_flags_horizontal = SIZE_EXPAND_FILL
	scroll.add_child(list)
	list.add_child(_heading("Add"))
	list.add_child(_palette_button("Block", "CSGBox3D", "A 2 m cube on the surface in the middle of the view", _add_block))
	list.add_child(_palette_button("Ramp", "CSGBox3D", "A ramp rising 2 m over 6 m, away from the camera", _add_ramp))
	list.add_child(_palette_button("Wedge", "PrismMesh", "A solid wedge rising 2 m over 6 m, away from the camera", _add_wedge))
	list.add_child(_palette_button("Pillar", "CylinderMesh", "An eight-sided pillar 1 m across and 3 m tall", _add_pillar))
	list.add_child(_palette_button("Rock", "SphereMesh", "A low-poly rock, a different one each time", _add_rock))
	list.add_child(_palette_button("Spawn", "Marker3D", "A spawn point for any team, facing away from the camera", _add_spawn))
	list.add_child(_palette_button("Health pack", "Add", "A health pack: a hurt player who touches it is healed to full", _add_health_pack))
	list.add_child(_palette_button("Barrel", "CylinderMesh", "An explosive barrel: it blows up like a rocket once it's taken %d damage" % P.BARREL_HEALTH, _add_barrel))
	list.add_child(_heading("Objectives"))
	for id in P.TEAMS.size():
		var team: String = P.TEAMS[id].name
		list.add_child(_palette_button("%s flag" % team.capitalize(), "Marker3D", "The %s team's flag base in capture the flag; hidden in other modes" % team, _add_flag.bind(id)))
	list.add_child(_palette_button("Point", "CylinderMesh", "A conquest point, %d m across; hidden in other modes" % int(P.POINT_RADIUS * 2), _add_point))
	list.add_child(_heading("Weapons"))
	list.add_child(_palette_button("Random", "Marker3D", "A spawner that picks a weapon each time it fills", _add_weapon.bind(P.WEAPON_NONE)))
	for id in P.WEAPONS:
		var weapon_name: String = P.WEAPONS[id].name
		list.add_child(_palette_button(weapon_name.capitalize(), "Marker3D", "A %s spawner" % weapon_name, _add_weapon.bind(id)))
	list.add_child(_heading("Vehicles"))
	for kind in P.VEHICLES:
		var kind_name: String = P.VEHICLES[kind].name
		list.add_child(_palette_button(kind_name.capitalize(), "VehicleBody3D", "A %s spawner, facing away from the camera" % kind_name, _add_vehicle.bind(kind)))
	list.add_child(_heading("Blueprints"))
	_blueprints = VBoxContainer.new()
	list.add_child(_blueprints)
	_blueprint_name = LineEdit.new()
	_blueprint_name.placeholder_text = "new blueprint name"
	_blueprint_name.text_submitted.connect(func(_text: String) -> void: _save_blueprint())
	list.add_child(_blueprint_name)
	list.add_child(_palette_button("Save selection", "Save", "Save the selection as a blueprint with the name above, for any map to use, and put a copy of it in the selection's place", _save_blueprint))
	list.add_child(_heading("Selection"))
	list.add_child(_palette_button("Duplicate", "Duplicate", "Copy the selection in place (Ctrl+D)", _duplicate))
	list.add_child(_palette_button("Delete", "Remove", "Delete the selection (Delete)", _delete))
	return scroll


## Shown when the edited scene isn't a map: open one or start one.
func _make_start() -> Control:
	var centre := CenterContainer.new()
	centre.size_flags_vertical = SIZE_EXPAND_FILL
	var box := VBoxContainer.new()
	box.custom_minimum_size.x = 360 * EditorInterface.get_editor_scale()
	centre.add_child(box)
	var about := Label.new()
	about.text = "The Map tab edits the map scenes in %s. Open one, or start a new one." % MAPS_SRC
	about.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(about)
	_maps = VBoxContainer.new()
	box.add_child(_maps)
	box.add_child(HSeparator.new())
	var row := HBoxContainer.new()
	_new_name = LineEdit.new()
	_new_name.placeholder_text = "new map name"
	_new_name.size_flags_horizontal = SIZE_EXPAND_FILL
	_new_name.text_submitted.connect(func(_text: String) -> void: _new_map())
	row.add_child(_new_name)
	var create := Button.new()
	create.text = "New map"
	create.pressed.connect(_new_map)
	row.add_child(create)
	box.add_child(row)
	_new_error = Label.new()
	_new_error.modulate = get_theme_color("error_color", "Editor")
	_new_error.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(_new_error)
	return centre


func _list_maps() -> void:
	for child in _maps.get_children():
		child.queue_free()
	for dir in [MAPS_SRC, BLUEPRINTS]:
		for file in _scene_files(dir):
			var b := Button.new()
			b.text = ("Open %s" if dir == MAPS_SRC else "Open blueprint %s") % file.get_basename()
			b.icon = get_theme_icon("PackedScene", "EditorIcons")
			b.alignment = HORIZONTAL_ALIGNMENT_LEFT
			b.pressed.connect(EditorInterface.open_scene_from_path.bind(dir + file))
			_maps.add_child(b)


## The palette's blueprints: a button that adds a copy of each, and one that
## opens it. The edited blueprint, and any that have it in them, can't go
## into it.
func _list_blueprints() -> void:
	for child in _blueprints.get_children():
		_blueprints.remove_child(child)
		child.queue_free()
	var editing := _root.scene_file_path if _is_blueprint(_root) else ""
	var files := _scene_files(BLUEPRINTS)
	for file in files:
		var path: String = BLUEPRINTS + file
		var row := HBoxContainer.new()
		var add := _palette_button(file.get_basename(), "PackedScene", "Add a copy of the %s blueprint on the surface in the middle of the view" % file.get_basename(), _add_blueprint.bind(path))
		add.size_flags_horizontal = SIZE_EXPAND_FILL
		add.clip_text = true
		add.disabled = not editing.is_empty() and (path == editing or _uses(path, editing))
		row.add_child(add)
		var edit := _icon_button("Edit", "Open the %s blueprint to change it. Saving it changes every copy and re-exports the maps that use it." % file.get_basename())
		edit.pressed.connect(EditorInterface.open_scene_from_path.bind(path))
		row.add_child(edit)
		_blueprints.add_child(row)
	if files.is_empty():
		var empty := Label.new()
		empty.text = "None yet. Select some blocks, name them below and save."
		empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_blueprints.add_child(empty)


## The scene files in `dir`, sorted, or none if it doesn't exist.
static func _scene_files(dir: String) -> Array:
	if not DirAccess.dir_exists_absolute(dir):
		return []
	var files := Array(DirAccess.get_files_at(dir)).filter(func(f: String) -> bool: return f.get_extension() == "tscn")
	files.sort()
	return files


## True if the scene at `file` has the scene at `target` in it, itself or
## inside another scene it has.
static func _uses(file: String, target: String, seen := {}) -> bool:
	for dep: String in ResourceLoader.get_dependencies(file):
		var path := dep.get_slice("::", 2) if dep.contains("::") else dep
		if path.get_extension() != "tscn" or seen.has(path):
			continue
		seen[path] = true
		if path == target or _uses(path, target, seen):
			return true
	return false


func _heading(text: String) -> Label:
	var label := Label.new()
	label.text = text
	label.theme_type_variation = "HeaderSmall"
	return label


## Toolbar and palette buttons leave the keyboard with the view, so its
## shortcuts keep working after a click.
func _icon_button(icon: String, tooltip: String) -> Button:
	var b := Button.new()
	b.flat = true
	b.focus_mode = FOCUS_NONE
	b.icon = get_theme_icon(icon, "EditorIcons")
	b.tooltip_text = tooltip
	return b


func _palette_button(text: String, icon: String, tooltip: String, action: Callable) -> Button:
	var b := Button.new()
	b.text = text
	b.icon = get_theme_icon(icon, "EditorIcons")
	b.tooltip_text = tooltip
	b.alignment = HORIZONTAL_ALIGNMENT_LEFT
	b.focus_mode = FOCUS_NONE
	b.pressed.connect(action)
	return b


func _spin(label: String, step: float, suffix: String, lo := -100000.0, hi := 100000.0) -> EditorSpinSlider:
	var s := EditorSpinSlider.new()
	s.label = label
	s.step = step
	s.suffix = suffix
	s.min_value = lo
	s.max_value = hi
	s.hide_slider = true
	s.custom_minimum_size.x = 70 * EditorInterface.get_editor_scale()
	s.size_flags_horizontal = SIZE_EXPAND_FILL
	return s


# Property panel

func _rebuild_props() -> void:
	for child in _props.get_children():
		_props.remove_child(child)
		child.queue_free()
	_updaters.clear()
	_props_node = null
	if _root == null:
		return
	var nodes := _selected()
	if nodes.is_empty():
		_props.add_child(_heading(_root.scene_file_path.get_file().get_basename()))
		var summary := Label.new()
		summary.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_props.add_child(summary)
		_updaters.append(func() -> void: summary.text = _summary())
		_update_props()
		return
	var node: Node3D = nodes.back()
	_props_node = node
	var kind := MapExport.kind_of(node)
	var kind_name := _kind_name(node, kind)
	if kind in [MapExport.Kind.BOX, MapExport.Kind.HULL] and MapExport.is_decor(node):
		kind_name += " (decoration)"
	var title := "%s: %s" % [kind_name, node.name]
	if nodes.size() > 1:
		title += " (and %d more)" % (nodes.size() - 1)
	_props.add_child(_heading(title))

	_vector_row("Position", ["x", "y", "z"], 0.01, "m",
		func() -> Vector3: return node.global_position,
		func(v: Vector3) -> void: _set_global(node, Transform3D(node.global_basis, v), "Move %s" % node.name))
	match kind:
		MapExport.Kind.BOX, MapExport.Kind.HULL:
			if MapView.size_of(node) != Vector3.ZERO:
				var labels := ["width", "height", "width"] if MapView.round_size(node) else ["x", "y", "z"]
				_vector_row("Size", labels, 0.01, "m",
					func() -> Vector3: return MapView.size_of(node),
					func(v: Vector3) -> void: _resize(node, v))
			_vector_row("Rotation", ["yaw", "pitch", "roll"], 0.1, "°", _rotation_of.bind(node), _set_rotation.bind(node), true)
		MapExport.Kind.SPAWN, MapExport.Kind.VEHICLE:
			var facing := _spin("yaw", 1, "°")
			facing.value_changed.connect(func(v: float) -> void: _set_rotation(Vector3(v, 0, 0), node))
			_updaters.append(func() -> void: facing.set_value_no_signal(_rotation_of(node).x))
			_props.add_child(_heading("Facing"))
			_props.add_child(facing)
		MapExport.Kind.NONE:
			_vector_row("Rotation", ["yaw", "pitch", "roll"], 0.1, "°", _rotation_of.bind(node), _set_rotation.bind(node), true)
	if kind == MapExport.Kind.SPAWN:
		_team_row(node)
	elif kind == MapExport.Kind.FLAG:
		var choices := {}
		for id in P.TEAMS.size():
			choices[id] = P.TEAMS[id].name.capitalize()
		_choice_row("Team", choices, node, "team")
	elif kind == MapExport.Kind.WEAPON:
		var choices := {P.WEAPON_NONE: "Random"}
		for id in P.WEAPONS:
			choices[id] = P.WEAPONS[id].name.capitalize()
		_choice_row("Weapon", choices, node, "weapon")
	elif kind == MapExport.Kind.VEHICLE:
		var choices := {}
		for k in P.VEHICLES:
			choices[k] = P.VEHICLES[k].name.capitalize()
		_choice_row("Vehicle", choices, node, "kind")
	if kind == MapExport.Kind.BOX or kind == MapExport.Kind.HULL:
		_colour_rows()
	if kind in DECOR_KINDS:
		_decor_row(node)
	if not node.scene_file_path.is_empty():
		_blueprint_rows(node)
	if (kind == MapExport.Kind.BOX or kind == MapExport.Kind.HULL) and MapView.size_of(node) == Vector3.ZERO:
		var note := Label.new()
		note.text = "Resize this mesh in the 3D tab, or by its scale; the Map tab resizes CSGBox3D blocks, wedges and pillars."
		note.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_props.add_child(note)
	if kind == MapExport.Kind.HULL:
		var hull := MapExport.hull_of(node)
		var check := Label.new()
		check.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		check.text = "Can't export: %s." % hull.error if hull.has("error") else "Exports as a hull with %d faces." % hull.faces.size()
		_props.add_child(check)
	_update_props()


func _update_props() -> void:
	if _props_node != null and not (is_instance_valid(_props_node) and _props_node.is_inside_tree()):
		# Deleted, or its addition undone; the selection follows shortly.
		_rebuild_props()
		return
	for read in _updaters:
		read.call()


## Three number fields for a Vector3, side by side or, if `stacked`, one
## above the other.
func _vector_row(title: String, labels: Array, step: float, suffix: String, read: Callable, write: Callable, stacked := false) -> void:
	_props.add_child(_heading(title))
	var row: BoxContainer = VBoxContainer.new() if stacked else HBoxContainer.new()
	var spins: Array[EditorSpinSlider] = []
	for i in 3:
		var s := _spin(labels[i], step, suffix)
		s.value_changed.connect(func(_v: float) -> void: write.call(Vector3(spins[0].value, spins[1].value, spins[2].value)))
		spins.append(s)
		row.add_child(s)
	_props.add_child(row)
	_updaters.append(func() -> void:
		var v: Vector3 = read.call()
		for i in 3:
			spins[i].set_value_no_signal(v[i]))


func _choice_row(title: String, choices: Dictionary, node: Node, property: String) -> void:
	_props.add_child(_heading(title))
	var options := OptionButton.new()
	for id in choices:
		options.add_item(choices[id], id)
	options.item_selected.connect(func(index: int) -> void:
		undo.create_action("Set %s of %s" % [property, node.name])
		undo.add_do_property(node, property, options.get_item_id(index))
		undo.add_undo_property(node, property, node.get(property))
		undo.commit_action())
	_props.add_child(options)
	_updaters.append(func() -> void: options.select(options.get_item_index(node.get(property))))


## Which team a spawn is for. A plain Marker3D spawn becomes a SpawnPoint
## the first time it's given one.
func _team_row(node: Node) -> void:
	_props.add_child(_heading("Team"))
	var options := OptionButton.new()
	options.add_item("Any", -1)
	for id in P.TEAMS.size():
		options.add_item(P.TEAMS[id].name.capitalize(), id)
	options.add_item("Free for all", P.SPAWN_FFA)
	options.tooltip_text = "In team modes, only this team spawns here. Spawns for any team are open to both. Free for all spawns are only for modes without teams, which then spawn only at those."
	options.item_selected.connect(func(index: int) -> void:
		var team := options.get_item_id(index)
		undo.create_action("Set team of %s" % node.name)
		if node.get_script() != SpawnPoint:
			undo.add_do_method(node, "set_script", SpawnPoint)
			undo.add_do_property(node, "team", team)
			undo.add_undo_method(node, "set_script", node.get_script())
		else:
			undo.add_do_property(node, "team", team)
			undo.add_undo_property(node, "team", node.team)
		undo.commit_action())
	_props.add_child(options)
	_updaters.append(func() -> void:
		var team: int = node.team if node.get_script() == SpawnPoint else -1
		options.select(options.get_item_index(team)))


## What a blueprint copy is, and buttons to open its blueprint or unlink it.
func _blueprint_rows(node: Node3D) -> void:
	var about := Label.new()
	about.text = "A copy of the %s blueprint. Changing the blueprint changes every copy, in every map." % node.scene_file_path.get_file().get_basename()
	about.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_props.add_child(about)
	var open := Button.new()
	open.text = "Open blueprint"
	open.icon = get_theme_icon("Edit", "EditorIcons")
	open.pressed.connect(EditorInterface.open_scene_from_path.bind(node.scene_file_path))
	_props.add_child(open)
	var unlink := Button.new()
	unlink.text = "Unlink"
	unlink.icon = get_theme_icon("Unlinked", "EditorIcons")
	unlink.tooltip_text = "Make this copy's blocks this map's own, to change them here. The blueprint no longer changes them."
	unlink.pressed.connect(_unlink.bind(node))
	_props.add_child(unlink)


## Makes a blueprint copy's nodes the map's own, so they save with the map
## and the blueprint no longer changes them. Blueprints inside it stay
## copies.
func _unlink(node: Node3D) -> void:
	var inside: Array[Node] = []
	var stack: Array[Node] = node.get_children()
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		if n.owner == node:
			inside.append(n)
			stack.append_array(n.get_children())
	undo.create_action("Unlink %s" % node.name)
	undo.add_do_method(node, "set_scene_file_path", "")
	for n in inside:
		undo.add_do_method(n, "set_owner", _root)
	for n in inside:
		undo.add_undo_method(n, "set_owner", node)
	undo.add_undo_method(node, "set_scene_file_path", node.scene_file_path)
	undo.commit_action()
	_rebuild_props()


## Whether the selection is decoration, which the game draws but nothing
## collides with. Greyed out, and ticked, when a group above it is.
func _decor_row(node: Node3D) -> void:
	var check := CheckBox.new()
	check.text = "Decoration"
	check.toggled.connect(_set_decor)
	_props.add_child(check)
	_updaters.append(func() -> void:
		var inherited: bool = not node.get_meta(MapExport.DECOR, false) and MapExport.is_decor(node)
		check.set_pressed_no_signal(MapExport.is_decor(node))
		check.disabled = inherited
		check.tooltip_text = "A group above this is decoration." if inherited else \
			"Drawn in the game, but players, bullets, rockets and vehicles go through it, and it doesn't widen the play area. On a group or blueprint copy, it covers every block inside.")


## Makes the selected blocks, hulls, groups and blueprint copies decoration,
## or solid again.
func _set_decor(on: bool) -> void:
	var nodes := _selected().filter(func(n: Node3D) -> bool: return MapExport.kind_of(n) in DECOR_KINDS)
	if nodes.is_empty():
		return
	var what: String = nodes[0].name if nodes.size() == 1 else "%d nodes" % nodes.size()
	undo.create_action(("Make %s decoration" if on else "Make %s solid") % what)
	for node in nodes:
		if on:
			undo.add_do_method(node, "set_meta", MapExport.DECOR, true)
		else:
			undo.add_do_method(node, "remove_meta", MapExport.DECOR)
		if node.has_meta(MapExport.DECOR):
			undo.add_undo_method(node, "set_meta", MapExport.DECOR, node.get_meta(MapExport.DECOR))
		else:
			undo.add_undo_method(node, "remove_meta", MapExport.DECOR)
	undo.commit_action()


## The selected blocks' colour: a picker, buttons to save the picked colour
## to the palette or go back to the game's default, and the palette.
func _colour_rows() -> void:
	_props.add_child(_heading("Colour"))
	var row := HBoxContainer.new()
	var picker := ColorPickerButton.new()
	picker.edit_alpha = false
	picker.size_flags_horizontal = SIZE_EXPAND_FILL
	picker.tooltip_text = "Pick any colour for the selected blocks"
	# Its presets are the editor's, shared by every project. The palette
	# below is this map's.
	picker.get_picker().presets_visible = false
	picker.color_changed.connect(func(c: Color) -> void: _set_colour(c, UndoRedo.MERGE_ENDS))
	row.add_child(picker)
	var save := _icon_button("Add", "Save the picked colour to this map's palette")
	save.pressed.connect(func() -> void: _add_to_palette(picker.color))
	row.add_child(save)
	var reset := _icon_button("Reload", "Back to the game's default colour")
	reset.pressed.connect(_set_colour.bind(Color(0, 0, 0, 0)))
	row.add_child(reset)
	_props.add_child(row)
	var swatches := HFlowContainer.new()
	_props.add_child(swatches)
	var empty := Label.new()
	empty.text = "This map's palette is empty. + saves the picked colour to it."
	empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_props.add_child(empty)
	# What the swatches show, so they're only rebuilt when it changes.
	var shown := [""]
	_updaters.append(func() -> void:
		var c := MapExport.box_colour(_props_node)
		picker.color = Models.BOX_COLOUR if c.a == 0 else c
		reset.disabled = c.a == 0
		var palette := _palette()
		var key := "%s %s" % [c.to_html(), palette]
		if key == shown[0]:
			return
		shown[0] = key
		for child in swatches.get_children():
			swatches.remove_child(child)
			child.queue_free()
		for i in palette.size():
			var p := palette[i]
			swatches.add_child(_swatch(p, i, c.a > 0 and p.to_html(false) == c.to_html(false)))
		empty.visible = palette.is_empty())


## The button for palette colour `index`, `c`. `current` outlines it: the
## block has it.
func _swatch(c: Color, index: int, current: bool) -> Button:
	var b := Button.new()
	b.focus_mode = FOCUS_NONE
	b.custom_minimum_size = Vector2.ONE * 24 * EditorInterface.get_editor_scale()
	b.tooltip_text = "%s\nClick to colour the selected blocks. Right-click to change it or take it out of the palette." % c.to_html(false)
	for state in ["normal", "hover", "pressed"]:
		var style := StyleBoxFlat.new()
		style.bg_color = c
		style.set_corner_radius_all(3)
		if current or state != "normal":
			style.set_border_width_all(2)
			style.border_color = get_theme_color("accent_color" if current else "font_color", "Editor")
		b.add_theme_stylebox_override(state, style)
	b.pressed.connect(_set_colour.bind(c))
	b.gui_input.connect(func(e: InputEvent) -> void:
		if e is InputEventMouseButton and e.button_index == MOUSE_BUTTON_RIGHT and e.pressed:
			_swatch_menu(b, index))
	return b


func _swatch_menu(swatch: Button, index: int) -> void:
	var menu := PopupMenu.new()
	menu.add_icon_item(get_theme_icon("ColorPick", "EditorIcons"), "Change colour", 0)
	menu.add_icon_item(get_theme_icon("Remove", "EditorIcons"), "Take out of the palette", 1)
	menu.id_pressed.connect(func(id: int) -> void:
		if id == 0:
			# Once the menu has closed, or closing it takes the picker too.
			_edit_palette_colour.call_deferred(swatch, index)
		else:
			_remove_from_palette(index))
	menu.popup_hide.connect(menu.queue_free)
	add_child(menu)
	menu.position = Vector2i(swatch.get_screen_position() + Vector2(0, swatch.size.y))
	menu.popup()


## Opens a picker for palette colour `index` under `anchor`. Every block in
## the map that had the colour when it opened follows it as it changes.
func _edit_palette_colour(anchor: Control, index: int) -> void:
	var old: Color = _palette()[index]
	var boxes := _boxes_coloured(old)
	var popup := PopupPanel.new()
	var picker := ColorPicker.new()
	picker.edit_alpha = false
	picker.presets_visible = false
	picker.color = old
	picker.color_changed.connect(func(c: Color) -> void: _change_palette_colour(index, c, boxes))
	popup.add_child(picker)
	popup.popup_hide.connect(popup.queue_free)
	add_child(popup)
	popup.position = Vector2i(anchor.get_screen_position() + Vector2(0, anchor.size.y))
	popup.popup()


## Sets palette colour `index` to `c`, and `boxes` to it with it. Changes in
## a row, as while dragging in the picker, undo as one.
func _change_palette_colour(index: int, c: Color, boxes: Array[Node3D]) -> void:
	var palette := _palette()
	if index >= palette.size():
		return
	palette[index] = c
	undo.create_action("Change a palette colour", UndoRedo.MERGE_ENDS)
	undo.add_do_method(_root, "set_meta", PALETTE, palette)
	undo.add_undo_method(_root, "set_meta", PALETTE, _palette())
	for node in boxes:
		# Deleted since the picker opened.
		if is_instance_valid(node) and node.is_inside_tree():
			_colour_block(node, c)
	undo.commit_action()


## Every block in the map whose colour is `c`.
func _boxes_coloured(c: Color) -> Array[Node3D]:
	var out: Array[Node3D] = []
	var stack: Array[Node] = [_root]
	while not stack.is_empty():
		var node: Node = stack.pop_back()
		if MapExport.kind_of(node) in [MapExport.Kind.BOX, MapExport.Kind.HULL]:
			var own := MapExport.box_colour(node)
			if own.a > 0 and own.to_html(false) == c.to_html(false):
				out.append(node)
		# A blueprint copy's blocks are the blueprint's to colour.
		if node == _root or node.scene_file_path.is_empty():
			stack.append_array(node.get_children())
	return out


## Gives every selected block a material of colour `c`, or none if `c` is
## transparent, so it's drawn in the game's default.
func _set_colour(c: Color, merge := UndoRedo.MERGE_DISABLE) -> void:
	var boxes := _selected().filter(func(n: Node3D) -> bool: return MapExport.kind_of(n) in [MapExport.Kind.BOX, MapExport.Kind.HULL])
	if boxes.is_empty():
		return
	undo.create_action("Colour %s" % boxes[0].name if boxes.size() == 1 else "Colour %d blocks" % boxes.size(), merge)
	for node in boxes:
		_colour_block(node, c)
	undo.commit_action()


## Adds colouring `node` `c` (none if transparent) to the open undo action.
func _colour_block(node: Node3D, c: Color) -> void:
	var property := "material" if node is CSGBox3D else "material_override"
	# A new material each time: blocks never share one, so changing one
	# block's colour, here or in the inspector, leaves the others alone.
	var mat: StandardMaterial3D = null
	if c.a > 0:
		mat = StandardMaterial3D.new()
		mat.albedo_color = c
	undo.add_do_property(node, property, mat)
	undo.add_undo_property(node, property, node.get(property))


## A copy of the palette, to change and hand to _set_palette.
func _palette() -> PackedColorArray:
	var palette: PackedColorArray = _root.get_meta(PALETTE, PackedColorArray())
	return palette.duplicate()


func _add_to_palette(c: Color) -> void:
	var palette := _palette()
	for p in palette:
		if p.to_html(false) == c.to_html(false):
			return
	palette.append(c)
	_set_palette(palette, "Add %s to the palette" % c.to_html(false))


func _remove_from_palette(index: int) -> void:
	var palette := _palette()
	if index < palette.size():
		var c := palette[index]
		palette.remove_at(index)
		_set_palette(palette, "Remove %s from the palette" % c.to_html(false))


func _set_palette(palette: PackedColorArray, action: String) -> void:
	undo.create_action(action)
	if palette.is_empty():
		undo.add_do_method(_root, "remove_meta", PALETTE)
	else:
		undo.add_do_method(_root, "set_meta", PALETTE, palette)
	if _root.has_meta(PALETTE):
		undo.add_undo_method(_root, "set_meta", PALETTE, _palette())
	else:
		undo.add_undo_method(_root, "remove_meta", PALETTE)
	undo.commit_action()


func _kind_name(node: Node, kind: int) -> String:
	if not node.scene_file_path.is_empty():
		return "Blueprint"
	match kind:
		MapExport.Kind.BOX:
			return "Block"
		MapExport.Kind.HULL:
			return "Wedge" if node.mesh is PrismMesh else "Pillar" if node.mesh is CylinderMesh else "Hull"
		MapExport.Kind.SPAWN:
			var team: String = node.team_name() if node.get_script() == SpawnPoint else ""
			return "Spawn" if team.is_empty() else "Spawn (%s)" % team
		MapExport.Kind.WEAPON:
			return "Weapon spawner"
		MapExport.Kind.VEHICLE:
			return "Vehicle spawner"
		MapExport.Kind.HEALTH:
			return "Health pack"
		MapExport.Kind.BARREL:
			return "Barrel"
		MapExport.Kind.FLAG:
			return "Flag (%s)" % node.team_name()
		MapExport.Kind.POINT:
			return "Point"
	return "Group" if node.get_child_count() > 0 else node.get_class()


## What the map has, blueprint copies' insides included, and what it still
## needs to export.
func _summary() -> String:
	var counts := {}
	var copies := 0
	var decor := 0
	var stack: Array[Node] = [_root]
	while not stack.is_empty():
		var node: Node = stack.pop_back()
		var kind := MapExport.kind_of(node)
		counts[kind] = counts.get(kind, 0) + 1
		if kind in [MapExport.Kind.BOX, MapExport.Kind.HULL] and MapExport.is_decor(node):
			decor += 1
		if node != _root and not node.scene_file_path.is_empty():
			copies += 1
		stack.append_array(node.get_children())
	var text := "%d blocks, %d hulls, %d spawns, %d weapon spawners, %d vehicle spawners, %d health packs, %d barrels, %d flags, %d points." % [
		counts.get(MapExport.Kind.BOX, 0), counts.get(MapExport.Kind.HULL, 0), counts.get(MapExport.Kind.SPAWN, 0),
		counts.get(MapExport.Kind.WEAPON, 0), counts.get(MapExport.Kind.VEHICLE, 0),
		counts.get(MapExport.Kind.HEALTH, 0), counts.get(MapExport.Kind.BARREL, 0),
		counts.get(MapExport.Kind.FLAG, 0), counts.get(MapExport.Kind.POINT, 0)]
	if decor > 0:
		text += " %d of the blocks and hulls are decoration." % decor
	if copies > 0:
		text += " %d blueprint copies." % copies
	if _is_blueprint(_root):
		return text + "\n\nThis is a blueprint. Saving it changes every copy of it and re-exports the maps that use it."
	if counts.get(MapExport.Kind.BOX, 0) + counts.get(MapExport.Kind.HULL, 0) == decor or counts.get(MapExport.Kind.SPAWN, 0) == 0:
		text += "\n\nA map needs at least one block that isn't decoration, and one spawn."
	return text + "\n\nAdd something from the left, or click a block in the view."


## Yaw, pitch and roll in degrees, the map format's order.
func _rotation_of(node: Node3D) -> Vector3:
	var e := node.global_basis.orthonormalized().get_euler()
	return Vector3(rad_to_deg(e.y), rad_to_deg(e.x), rad_to_deg(e.z))


func _set_rotation(degrees: Vector3, node: Node3D) -> void:
	var turn := Basis.from_euler(Vector3(deg_to_rad(degrees.y), deg_to_rad(degrees.x), deg_to_rad(degrees.z)))
	var b := turn * Basis.from_scale(node.global_basis.get_scale())
	_set_global(node, Transform3D(b, node.global_position), "Rotate %s" % node.name)


## Moves the node to `t` in the scene. Changes made in a row, as while
## dragging a number, undo as one.
func _set_global(node: Node3D, t: Transform3D, action: String) -> void:
	var parent := node.get_parent()
	var parent_t: Transform3D = parent.global_transform if parent is Node3D else Transform3D()
	var local := parent_t.affine_inverse() * t
	undo.create_action(action, UndoRedo.MERGE_ENDS)
	undo.add_do_property(node, "transform", local)
	undo.add_undo_property(node, "transform", node.transform)
	undo.commit_action()


## Resizes a block, wedge or pillar. A pillar takes its width from whichever
## of X and Z changed.
func _resize(node: Node3D, v: Vector3) -> void:
	if MapView.round_size(node):
		var old := MapView.size_of(node)
		v.x = v.z if v.x == old.x else v.x
		v.z = v.x
	var change := MapView.resized(node, v)
	undo.create_action("Resize %s" % node.name, UndoRedo.MERGE_ENDS)
	undo.add_do_property(node, change[0], change[1])
	undo.add_undo_property(node, change[0], node.get(change[0]))
	undo.commit_action()


# Adding, copying and deleting

func _add_block() -> void:
	var box := CSGBox3D.new()
	box.name = "Block"
	box.size = Vector3(2, 2, 2)
	_add(box, "Blocks", true, Transform3D(Basis(), _view.drop_point() + Vector3.UP * box.size.y / 2))


func _add_ramp() -> void:
	var box := CSGBox3D.new()
	box.name = "Ramp"
	box.size = RAMP_SIZE
	# Positive pitch raises the -Z end, so the ramp climbs away from the
	# camera, from where the low edge of its top meets the drop point.
	var b := Basis.from_euler(Vector3(RAMP_PITCH, _view.facing(), 0))
	var low_edge := b * Vector3(0, RAMP_SIZE.y / 2, RAMP_SIZE.z / 2)
	_add(box, "Blocks", true, Transform3D(b, _view.drop_point() - low_edge))


func _add_wedge() -> void:
	var mesh := PrismMesh.new()
	# The top meets the left end, so the slope rises toward -X.
	mesh.left_to_right = 0.0
	mesh.size = WEDGE_SIZE
	var wedge := MeshInstance3D.new()
	wedge.name = "Wedge"
	wedge.mesh = mesh
	# Turned so the slope rises away from the camera, with its low edge at
	# the drop point.
	var b := Basis(Vector3.UP, _view.facing()) * Basis(Vector3.UP, -PI / 2)
	var low_edge := b * Vector3(WEDGE_SIZE.x / 2, -WEDGE_SIZE.y / 2, 0)
	_add(wedge, "Blocks", true, Transform3D(b, _view.drop_point() - low_edge))


func _add_pillar() -> void:
	var mesh := CylinderMesh.new()
	mesh.top_radius = PILLAR_RADIUS
	mesh.bottom_radius = PILLAR_RADIUS
	mesh.height = PILLAR_HEIGHT
	mesh.radial_segments = PILLAR_SIDES
	mesh.rings = 0
	var pillar := MeshInstance3D.new()
	pillar.name = "Pillar"
	pillar.mesh = mesh
	_add(pillar, "Blocks", true, Transform3D(Basis(), _view.drop_point() + Vector3.UP * PILLAR_HEIGHT / 2))


func _add_rock() -> void:
	var rock := MeshInstance3D.new()
	rock.name = "Rock"
	rock.mesh = _rock_mesh(randi())
	_add(rock, "Blocks", true, Transform3D(Basis(), _view.drop_point()))


## A low-poly rock about 2 m across and 1.3 m tall, resting on y = 0: the
## space inside 14 planes, the faces of a cube and an octahedron, each
## tilted and moved a little at random. That's always convex, so it exports
## as a hull.
static func _rock_mesh(seed_: int) -> ArrayMesh:
	var rng := RandomNumberGenerator.new()
	rng.seed = seed_
	var planes: Array[Plane] = []
	for n: Vector3 in [Vector3.RIGHT, Vector3.LEFT, Vector3.UP, Vector3.DOWN, Vector3.FORWARD, Vector3.BACK]:
		planes.append(Plane(n, 1.0))
	for i in 8:
		planes.append(Plane(Vector3(1 if i & 1 else -1, 1 if i & 2 else -1, 1 if i & 4 else -1).normalized(), 1.25))
	var squash := Vector3(1.0, 0.65, 0.85)
	for k in planes.size():
		var axis := Vector3(rng.randf_range(-1, 1), rng.randf_range(-1, 1), rng.randf_range(-1, 1)).normalized()
		var n := planes[k].normal.rotated(axis, rng.randf_range(0.0, 0.3))
		# Squashing the space squashes each plane's normal the other way.
		var squashed := (n / squash).normalized()
		planes[k] = Plane(squashed, planes[k].d * rng.randf_range(0.85, 1.1) * (n.dot(squashed * squash)))
	# Corners: where three planes meet, inside the rest.
	var corners := PackedVector3Array()
	for a in planes.size():
		for b in range(a + 1, planes.size()):
			for c in range(b + 1, planes.size()):
				var p = planes[a].intersect_3(planes[b], planes[c])
				if p == null:
					continue
				var inside := true
				for q in planes:
					inside = inside and q.distance_to(p) <= 1e-4
				var seen := false
				for x in corners:
					seen = seen or x.distance_to(p) < 1e-3
				if inside and not seen:
					corners.append(p)
	var bottom := INF
	for p in corners:
		bottom = minf(bottom, p.y)
	var tool := SurfaceTool.new()
	tool.begin(Mesh.PRIMITIVE_TRIANGLES)
	for q in planes:
		var ids := PackedInt32Array()
		for k in corners.size():
			if absf(q.distance_to(corners[k])) < 1e-3:
				ids.append(k)
		if ids.size() < 3:
			continue
		var outline := MapExport._outline(corners, ids, q.normal)
		tool.set_normal(q.normal)
		# The outline is counter-clockwise seen from outside, and Godot draws
		# clockwise as the front.
		for k in range(1, outline.size() - 1):
			for i in [0, k + 1, k]:
				tool.add_vertex(corners[outline[i]] - Vector3(0, bottom, 0))
	return tool.commit()


func _add_spawn() -> void:
	var marker := SpawnPoint.new()
	marker.name = "Spawn"
	_add(marker, "Spawns", false, Transform3D(Basis(Vector3.UP, _view.facing()), _view.drop_point()))


func _add_health_pack() -> void:
	var pack := HealthPack.new()
	pack.name = "HealthPack"
	_add(pack, "HealthPacks", false, Transform3D(Basis(), _view.drop_point()))


func _add_barrel() -> void:
	var barrel := Barrel.new()
	barrel.name = "Barrel"
	_add(barrel, "Barrels", false, Transform3D(Basis(), _view.drop_point()))


func _add_flag(team: int) -> void:
	var flag := FlagBase.new()
	flag.team = team
	flag.name = "%sFlag" % P.TEAMS[team].name.capitalize()
	_add(flag, "Objectives", false, Transform3D(Basis(), _view.drop_point()))


func _add_point() -> void:
	var point := ControlPoint.new()
	point.name = "Point"
	_add(point, "Objectives", false, Transform3D(Basis(), _view.drop_point()))


func _add_weapon(id: int) -> void:
	var spawner := WeaponSpawner.new()
	spawner.weapon = id
	spawner.name = "Weapon" + (P.WEAPONS[id].name.capitalize() if P.WEAPONS.has(id) else "")
	_add(spawner, "Weapons", false, Transform3D(Basis(), _view.drop_point()))


func _add_vehicle(kind: int) -> void:
	var spawner := VehicleSpawner.new()
	spawner.kind = kind
	spawner.name = P.VEHICLES[kind].name.capitalize()
	_add(spawner, "Vehicles", false, Transform3D(Basis(Vector3.UP, _view.facing()), _view.drop_point()))


func _add_blueprint(path: String) -> void:
	var packed := load(path) as PackedScene
	var node: Node = packed.instantiate(PackedScene.GEN_EDIT_STATE_INSTANCE) if packed != null else null
	if not node is Node3D:
		if node != null:
			node.free()
		_report({"ok": false, "message": "%s isn't a blueprint scene" % path})
		return
	_add(node, "Blueprints", true, Transform3D(Basis(), _view.drop_point()))


## Saves the selection as BLUEPRINTS/NAME.tscn, NAME from the palette, with
## its origin at the bottom middle of the selection, and puts a copy of it in
## the selection's place. Undo puts the selection back, but the blueprint
## stays saved.
func _save_blueprint() -> void:
	var nodes := _top_selected()
	var bp_name := _blueprint_name.text.strip_edges()
	var path := BLUEPRINTS + bp_name + ".tscn"
	var problem := ""
	if nodes.is_empty():
		problem = "select the blocks to save first"
	elif RegEx.create_from_string(NAME_PATTERN).search(bp_name) == null:
		problem = "a blueprint name is 1 to 32 letters, digits, _ and -"
	elif FileAccess.file_exists(path):
		problem = "%s already exists. Open it to change it, or pick another name" % path
	if not problem.is_empty():
		_report({"ok": false, "message": problem}, "Blueprint not saved")
		return

	var box := _view.bounds(nodes)
	var pivot: Vector3 = nodes.back().global_position if box == AABB() else Vector3(box.get_center().x, box.position.y, box.get_center().z)
	if _view.snap:
		pivot.x = snappedf(pivot.x, _view.snap_step)
		pivot.z = snappedf(pivot.z, _view.snap_step)
	var origin := Transform3D(Basis(), pivot)
	var blueprint := Node3D.new()
	blueprint.name = bp_name.to_pascal_case()
	for node in nodes:
		var copy: Node3D = node.duplicate()
		copy.transform = origin.affine_inverse() * node.global_transform
		# Decoration from a group above the selection stays decoration.
		if MapExport.is_decor(node):
			copy.set_meta(MapExport.DECOR, true)
		blueprint.add_child(copy, true)
		_own(copy, blueprint)
	var packed := PackedScene.new()
	var err := packed.pack(blueprint)
	blueprint.free()
	if err == OK:
		err = DirAccess.make_dir_recursive_absolute(BLUEPRINTS)
	if err == OK:
		err = ResourceSaver.save(packed, path)
	if err != OK:
		_report({"ok": false, "message": "couldn't save %s: %s" % [path, error_string(err)]}, "Blueprint not saved")
		return
	EditorInterface.get_resource_filesystem().update_file(path)
	_blueprint_name.text = ""
	_blueprint_name.release_focus()
	_list_blueprints()

	var saved := ResourceLoader.load(path, "", ResourceLoader.CACHE_MODE_REPLACE) as PackedScene
	var instance := saved.instantiate(PackedScene.GEN_EDIT_STATE_INSTANCE) as Node3D
	# The copy goes next to the last solid node, so a decoration group
	# doesn't make the solid blocks in it decoration too.
	var solid := nodes.filter(func(n: Node3D) -> bool: return not MapExport.is_decor(n))
	var last: Node3D = solid.back() if not solid.is_empty() else nodes.back()
	var parent := last.get_parent()
	var parent_t: Transform3D = parent.global_transform if parent is Node3D else Transform3D()
	instance.transform = parent_t.affine_inverse() * origin
	undo.create_action("Save blueprint %s" % bp_name)
	for node in nodes:
		undo.add_do_method(node.get_parent(), "remove_child", node)
		undo.add_undo_method(node.get_parent(), "add_child", node, true)
		undo.add_undo_method(node.get_parent(), "move_child", node, node.get_index())
		undo.add_undo_reference(node)
	undo.add_do_method(parent, "add_child", instance, true)
	undo.add_do_method(instance, "set_owner", _root)
	undo.add_do_reference(instance)
	undo.add_undo_method(parent, "remove_child", instance)
	undo.commit_action()
	_select([instance])
	_report({"ok": true, "message": "saved %s, and put a copy of it in the selection's place" % path})


## Makes `owner_` the owner of `node` and everything under it, except the
## insides of blueprint copies, which their own scene owns.
static func _own(node: Node, owner_: Node) -> void:
	node.owner = owner_
	if node.scene_file_path.is_empty():
		for child in node.get_children():
			_own(child, owner_)


## Adds `node` at `t` in the scene, undoably, and selects it. Spawners go in
## the root's child named `group`, made if it's missing. Blocks and
## blueprint copies (`follow_selection`) go next to the selected block or
## copy, or into the selected group, if there is one.
func _add(node: Node3D, group: String, follow_selection: bool, t: Transform3D) -> void:
	if _root == null:
		node.free()
		return
	var parent: Node = _root.get_node_or_null(NodePath(group))
	var selected := _selected()
	if follow_selection and not selected.is_empty():
		var last: Node3D = selected.back()
		var kind := MapExport.kind_of(last)
		if kind == MapExport.Kind.BOX or kind == MapExport.Kind.HULL or not last.scene_file_path.is_empty():
			parent = last.get_parent()
		elif kind == MapExport.Kind.NONE:
			parent = last
	var new_group: Node3D = null
	if parent == null:
		new_group = Node3D.new()
		new_group.name = group
		parent = new_group
	var parent_t: Transform3D = _root.global_transform if new_group != null else parent.global_transform if parent is Node3D else Transform3D()
	node.transform = parent_t.affine_inverse() * t
	undo.create_action("Add %s" % node.name)
	if new_group != null:
		undo.add_do_method(_root, "add_child", new_group, true)
		undo.add_do_method(new_group, "set_owner", _root)
		undo.add_do_reference(new_group)
		undo.add_undo_method(_root, "remove_child", new_group)
	undo.add_do_method(parent, "add_child", node, true)
	undo.add_do_method(node, "set_owner", _root)
	undo.add_do_reference(node)
	undo.add_undo_method(parent, "remove_child", node)
	undo.commit_action()
	_select([node])


## Copies each selected node next to itself, and selects the copies.
func _duplicate() -> void:
	var nodes := _top_selected()
	if nodes.is_empty():
		return
	var copies: Array[Node3D] = []
	undo.create_action("Duplicate")
	for node in nodes:
		var copy: Node3D = node.duplicate()
		var parent := node.get_parent()
		undo.add_do_method(parent, "add_child", copy, true)
		undo.add_do_method(parent, "move_child", copy, node.get_index() + 1)
		var owned: Array[Node] = [copy]
		while not owned.is_empty():
			var n: Node = owned.pop_back()
			undo.add_do_method(n, "set_owner", _root)
			# A blueprint copy's insides stay its own.
			if n.scene_file_path.is_empty():
				owned.append_array(n.get_children())
		undo.add_do_reference(copy)
		undo.add_undo_method(parent, "remove_child", copy)
		copies.append(copy)
	undo.commit_action()
	_select(copies)


func _delete() -> void:
	var nodes := _top_selected()
	if nodes.is_empty():
		return
	undo.create_action("Delete")
	for node in nodes:
		var parent := node.get_parent()
		undo.add_do_method(parent, "remove_child", node)
		undo.add_undo_method(parent, "add_child", node, true)
		undo.add_undo_method(parent, "move_child", node, node.get_index())
		undo.add_undo_reference(node)
	undo.commit_action()


## Selected nodes in the map, last selected last.
func _selected() -> Array[Node3D]:
	var out: Array[Node3D] = []
	if _root == null:
		return out
	for node in EditorInterface.get_selection().get_selected_nodes():
		if node is Node3D and node != _root and _root.is_ancestor_of(node):
			out.append(node)
	return out


## Selected nodes in the map with no selected ancestor.
func _top_selected() -> Array[Node3D]:
	var out: Array[Node3D] = []
	if _root == null:
		return out
	for node in EditorInterface.get_selection().get_transformable_selected_nodes():
		if node is Node3D and node != _root and _root.is_ancestor_of(node):
			out.append(node)
	return out


func _select(nodes: Array[Node3D]) -> void:
	var selection := EditorInterface.get_selection()
	selection.clear()
	for node in nodes:
		selection.add_node(node)


# Files

## Writes maps/NAME.map for a map scene, whose file is `path` (by default
## the scene's own). Returns MapExport.write's result.
func _export(root: Node, path := "") -> Dictionary:
	if root == null:
		return {"ok": false, "message": "no map scene is open"}
	if path.is_empty():
		path = root.scene_file_path
	var map_name := path.get_file().get_basename()
	if RegEx.create_from_string(NAME_PATTERN).search(map_name) == null:
		return {"ok": false, "message": "%s: map names are 1 to 32 letters, digits, _ and -" % path}
	var repo := ProjectSettings.globalize_path("res://").path_join("..").simplify_path()
	var result := MapExport.write(root, repo.path_join("maps/%s.map" % map_name), path)
	result.message = result.message.replace(repo + "/", "")
	return result


## Exports the map as it stands, saved or not, to WALK_MAP and plays
## WALK_SCENE on it, starting on the surface in the middle of the view and
## facing the way the view does.
func _walk() -> void:
	var result := MapExport.write(_root, ProjectSettings.globalize_path(WALK_MAP), _root.scene_file_path)
	if not result.ok:
		_report(result, "Can't walk the map")
		return
	var start := ConfigFile.new()
	start.set_value("walk", "pos", _view.drop_point())
	start.set_value("walk", "yaw", _view.facing())
	start.save(WALK_START)
	EditorInterface.play_custom_scene(WALK_SCENE)


## Re-exports every map scene that has the blueprint at `path` in it, from
## the saved files, so a map's unsaved changes wait for it to be saved.
## Returns {ok, message} like _export.
func _export_users(path: String) -> Dictionary:
	var wrote: Array[String] = []
	var errors: Array[String] = []
	for file in _scene_files(MAPS_SRC):
		var map_path: String = MAPS_SRC + file
		if not _uses(map_path, path):
			continue
		# Deep, so the blueprints come from disk too, whatever's cached.
		var packed := ResourceLoader.load(map_path, "", ResourceLoader.CACHE_MODE_IGNORE_DEEP) as PackedScene
		if packed == null:
			errors.append("can't load %s" % map_path)
			continue
		var scene := packed.instantiate()
		var result := _export(scene, map_path)
		scene.free()
		if result.ok:
			wrote.append(file.get_basename())
		else:
			errors.append("%s: %s" % [file.get_basename(), result.message.replace("\n", "; ")])
	var bp_name := path.get_file().get_basename()
	if not errors.is_empty():
		return {"ok": false, "message": "; ".join(errors)}
	if wrote.is_empty():
		return {"ok": true, "message": "no maps use the %s blueprint yet" % bp_name}
	return {"ok": true, "message": "re-exported the maps that use the %s blueprint: %s" % [bp_name, ", ".join(wrote)]}


## Shows `result` in the status line and a toast, after `failed` if it
## failed.
func _report(result: Dictionary, failed := "Map not exported") -> void:
	var message: String = result.message if result.ok else "%s: %s" % [failed, result.message.replace("\n", "; ")]
	_status.text = message
	_status.tooltip_text = message
	var severity := EditorToaster.SEVERITY_INFO if result.ok else EditorToaster.SEVERITY_WARNING
	EditorInterface.get_editor_toaster().push_toast(message, severity)


## Saves res://maps_src/NAME.tscn as a 30 m walled square with a spawn at
## each end, which exports and plays as it is, and opens it.
func _new_map() -> void:
	var map_name := _new_name.text.strip_edges()
	var path := MAPS_SRC + map_name + ".tscn"
	if RegEx.create_from_string(NAME_PATTERN).search(map_name) == null:
		_new_error.text = "A map name is 1 to 32 letters, digits, _ and -."
		return
	if FileAccess.file_exists(path):
		_new_error.text = "%s already exists." % path
		return
	var root := Node3D.new()
	root.name = map_name.to_pascal_case()
	var walls := Node3D.new()
	walls.name = "Walls"
	root.add_child(walls)
	for w in [["North", Vector3(0, 1.5, -15.5), Vector3(32, 3, 1)], ["South", Vector3(0, 1.5, 15.5), Vector3(32, 3, 1)],
			["West", Vector3(-15.5, 1.5, 0), Vector3(1, 3, 30)], ["East", Vector3(15.5, 1.5, 0), Vector3(1, 3, 30)]]:
		var box := CSGBox3D.new()
		box.name = w[0]
		box.position = w[1]
		box.size = w[2]
		walls.add_child(box)
	var spawns := Node3D.new()
	spawns.name = "Spawns"
	root.add_child(spawns)
	for s in [["Spawn", Vector3(0, 0, 10), 0.0], ["Spawn2", Vector3(0, 0, -10), PI]]:
		var marker := SpawnPoint.new()
		marker.name = s[0]
		marker.position = s[1]
		marker.rotation.y = s[2]
		spawns.add_child(marker)
	var stack: Array[Node] = root.get_children()
	while not stack.is_empty():
		var n: Node = stack.pop_back()
		n.owner = root
		stack.append_array(n.get_children())
	var packed := PackedScene.new()
	var err := packed.pack(root)
	root.free()
	if err == OK:
		err = ResourceSaver.save(packed, path)
	if err != OK:
		_new_error.text = "Couldn't save %s: %s" % [path, error_string(err)]
		return
	_new_error.text = ""
	_new_name.text = ""
	EditorInterface.get_resource_filesystem().update_file(path)
	EditorInterface.open_scene_from_path(path)
