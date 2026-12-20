extends CanvasLayer
## The Escape menu, over everything else: Game (change our name while
## playing, back to the game, leave the server, quit), Graphics, Sound, and Controls for the mouse and keyboard
## and for a gamepad. The menu action (Escape or Start) opens and closes it, on the
## connect screen too, where the Settings button also opens it. It doesn't
## pause the game, but main.gd sends no movement or buttons while the mouse
## is free.
##
## Each change goes to settings.gd at once, which main.gd applies, and the
## file is written when the menu closes. To rebind an action, click its
## binding and press the key, mouse button or gamepad button for it; the
## menu action leaves it as it was, and right-clicking a binding clears it.
## LB and RB switch tabs.

const Controls := preload("res://game/controls.gd")
const P := preload("res://net/protocol.gd")
const UiTheme := preload("res://game/ui_theme.gd")
## Window sizes offered, those that fit on the screen, along with the
## screen's own and the window's current size.
const RESOLUTIONS: Array[Vector2i] = [
	Vector2i(1280, 720), Vector2i(1366, 768), Vector2i(1600, 900), Vector2i(1920, 1080),
	Vector2i(2560, 1440), Vector2i(3440, 1440), Vector2i(3840, 2160),
]
const MAX_FPS := [0, 30, 60, 120, 144, 165, 240, 360]
## The pages LB and RB step through: [tab, Controls tab or -1].
const PAGES := [[0, -1], [1, -1], [2, -1], [3, 0], [3, 1]]

## The panel's size, or as near as the window has room for.
const PANEL_SIZE := Vector2(760, 600)

## main.gd sets this before adding the menu.
var settings

var _root: Control
var _panel: PanelContainer
## Game, Graphics, Sound, Controls.
var _tabs: TabContainer
## Mouse & keyboard, Gamepad.
var _control_tabs: TabContainer
var _resume: Button
var _leave: Button
## Shown only while playing: a new name, the button and how it went.
var _rename_row: Control
var _rename_field: LineEdit
var _rename_status: Label
var _resolution: OptionButton
## The third-person box, which the third_person action also flips, so
## open() sets it again.
var _third_person: CheckBox
## Every binding button: [button, action, device, slot].
var _binding_buttons: Array = []
## The binding being changed: {button, action, device, slot}, or empty.
var _capture := {}


func _ready() -> void:
	layer = 2
	_build()
	settings.changed.connect(_on_setting_changed)
	Net.rename_refused.connect(func(reason: int) -> void:
		_set_rename_status(P.reject_text(reason), UiTheme.DANGER))
	Net.player_renamed.connect(func(id: int, player_name: String) -> void:
		if id == Net.player_id:
			_rename_field.text = player_name
			_set_rename_status("you're now %s" % player_name, UiTheme.MUTED))


func _input(event: InputEvent) -> void:
	if not _capture.is_empty():
		if event is InputEventMouseMotion:
			return
		_capture_input(event)
	elif event.is_action_pressed("menu"):
		toggle()
	elif is_open() and event is InputEventJoypadButton and event.pressed \
			and event.button_index in [JOY_BUTTON_LEFT_SHOULDER, JOY_BUTTON_RIGHT_SHOULDER]:
		_step_page(1 if event.button_index == JOY_BUTTON_RIGHT_SHOULDER else -1)
	else:
		return
	get_viewport().set_input_as_handled()


func is_open() -> bool:
	return _root.visible


func toggle() -> void:
	if is_open():
		close()
	else:
		open()


func open() -> void:
	var connected := Net.state != Net.State.DISCONNECTED
	_resume.text = "Resume" if connected else "Back"
	_leave.visible = connected
	_rename_row.visible = Net.state == Net.State.JOINED and not Net.spectating and not Net.offline
	_rename_field.text = Net.player_name()
	_set_rename_status("", UiTheme.MUTED)
	_fill_resolutions()
	_refresh_bindings()
	_third_person.set_pressed_no_signal(settings.get_value("display/third_person"))
	_third_person.text = "On" if _third_person.button_pressed else "Off"
	_root.show()
	Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
	_focus_page()


## Hides the menu, saves the settings, and takes the mouse back if in a game.
func close() -> void:
	_end_capture()
	_root.hide()
	settings.write()
	if Net.state == Net.State.JOINED:
		Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _quit() -> void:
	settings.write()
	get_tree().quit()


func _rename() -> void:
	var player_name := _rename_field.text.strip_edges()
	if player_name == Net.player_name():
		return
	_set_rename_status("renaming...", UiTheme.CYAN)
	Net.rename(player_name)


func _set_rename_status(text: String, colour: Color) -> void:
	_rename_status.text = text
	_rename_status.add_theme_color_override("font_color", colour)
	_rename_status.visible = not text.is_empty()


func _on_setting_changed(key: String) -> void:
	# The window takes a moment to change mode.
	if key == "display/window_mode":
		_fill_resolutions.call_deferred()


## Takes a press while rebinding: one for the device being bound becomes the
## binding, and the menu action cancels.
func _capture_input(event: InputEvent) -> void:
	if event.is_action_pressed("menu"):
		_end_capture()
		return
	var binding := Controls.binding_of(event)
	if binding.is_empty() or Controls.device_of(binding) != _capture.device:
		return
	Controls.set_binding(settings, _capture.action, _capture.device, _capture.slot, binding)
	_end_capture()


func _start_capture(button: Button, action: String, device: int, slot: int) -> void:
	_end_capture()
	button.text = "press a key or button..." if device == Controls.KEYS else "press a button..."
	_capture = {"button": button, "action": action, "device": device, "slot": slot}


func _end_capture() -> void:
	if not _capture.is_empty():
		_capture = {}
		_refresh_bindings()


func _clear_binding(event: InputEvent, action: String, device: int, slot: int) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_RIGHT and _capture.is_empty():
		Controls.set_binding(settings, action, device, slot, "")
		_refresh_bindings()
		get_viewport().set_input_as_handled()


func _reset_bindings(device: int) -> void:
	_end_capture()
	Controls.reset(settings, device)
	_refresh_bindings()


func _refresh_bindings() -> void:
	for entry in _binding_buttons:
		var list := Controls.bindings(settings, entry[1], entry[2])
		var slot: int = entry[3]
		entry[0].text = Controls.binding_text(list[slot] if slot < list.size() else "")


## Lists window sizes that fit on the screen, with the window's own
## selected. Only windowed mode can change it.
func _fill_resolutions() -> void:
	_resolution.clear()
	var screen := DisplayServer.screen_get_size(DisplayServer.window_get_current_screen())
	var current := get_window().size
	var sizes: Array[Vector2i] = []
	for s in RESOLUTIONS:
		if s.x <= screen.x and s.y <= screen.y:
			sizes.append(s)
	for s in [screen, current]:
		if s.x > 0 and s.y > 0 and s not in sizes:
			sizes.append(s)
	sizes.sort_custom(func(a: Vector2i, b: Vector2i) -> bool: return a.x * a.y < b.x * b.y)
	for s in sizes:
		_resolution.add_item("%d x %d" % [s.x, s.y])
		_resolution.set_item_metadata(_resolution.item_count - 1, s)
		if s == current:
			_resolution.select(_resolution.item_count - 1)
	_resolution.disabled = settings.get_value("display/window_mode") != Window.MODE_WINDOWED


func _step_page(step: int) -> void:
	var at := 0
	for i in PAGES.size():
		if PAGES[i][0] == _tabs.current_tab and (PAGES[i][1] < 0 or PAGES[i][1] == _control_tabs.current_tab):
			at = i
	var page: Array = PAGES[wrapi(at + step, 0, PAGES.size())]
	_tabs.current_tab = page[0]
	if page[1] >= 0:
		_control_tabs.current_tab = page[1]
	_focus_page()


## Focuses the first control on the page showing, for a gamepad.
func _focus_page() -> void:
	if _tabs.current_tab == 0:
		_resume.grab_focus()
		return
	var page: Control = _tabs.get_current_tab_control()
	if _tabs.current_tab == 3:
		page = _control_tabs.get_current_tab_control()
	var first := page.find_next_valid_focus()
	if first != null:
		first.grab_focus()


## The vertical field of view and how wide that makes the window's view.
func _fov_text(degrees: float) -> String:
	var size := get_viewport().get_visible_rect().size
	var aspect := size.x / size.y if size.y > 0 else 16.0 / 9.0
	var across := rad_to_deg(2.0 * atan(tan(deg_to_rad(degrees) / 2.0) * aspect))
	return "%d° (%d° across)" % [roundi(degrees), roundi(across)]


func _build() -> void:
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.theme = UiTheme.theme()
	_root.hide()
	add_child(_root)
	# Takes the clicks around the panel, so they don't reach the game.
	var dim := ColorRect.new()
	dim.color = Color(UiTheme.BG, 0.7)
	dim.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.add_child(dim)
	var center := CenterContainer.new()
	center.set_anchors_preset(Control.PRESET_FULL_RECT)
	center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(center)
	_panel = PanelContainer.new()
	center.add_child(_panel)
	_fit_panel()
	get_viewport().size_changed.connect(_fit_panel)
	var layout := VBoxContainer.new()
	layout.add_theme_constant_override("separation", 10)
	_panel.add_child(layout)
	var title := Label.new()
	title.theme_type_variation = "Heading"
	title.text = "LANSGIBBING // MENU"
	layout.add_child(title)

	_tabs = TabContainer.new()
	_tabs.size_flags_vertical = Control.SIZE_EXPAND_FILL
	layout.add_child(_tabs)
	_tabs.add_child(_game_tab())
	_tabs.set_tab_title(0, "Game")
	_tabs.add_child(_scroll(_graphics_tab()))
	_tabs.set_tab_title(1, "Graphics")
	_tabs.add_child(_scroll(_sound_tab()))
	_tabs.set_tab_title(2, "Sound")
	_control_tabs = TabContainer.new()
	_tabs.add_child(_control_tabs)
	_tabs.set_tab_title(3, "Controls")
	_control_tabs.add_child(_scroll(_keys_tab()))
	_control_tabs.set_tab_title(0, "Mouse & keyboard")
	_control_tabs.add_child(_scroll(_pad_tab()))
	_control_tabs.set_tab_title(1, "Gamepad")
	_refresh_bindings()


func _game_tab() -> Control:
	var center := CenterContainer.new()
	var box := VBoxContainer.new()
	box.custom_minimum_size.x = 320
	box.add_theme_constant_override("separation", 12)
	center.add_child(box)
	_rename_row = VBoxContainer.new()
	box.add_child(_rename_row)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	_rename_row.add_child(row)
	_rename_field = LineEdit.new()
	_rename_field.max_length = P.MAX_NAME_BYTES
	_rename_field.placeholder_text = "your name"
	_rename_field.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	# Enter renames and keeps the field, to try again after a refusal.
	_rename_field.keep_editing_on_text_submit = true
	_rename_field.text_submitted.connect(func(_text: String) -> void: _rename())
	row.add_child(_rename_field)
	_button(row, "Rename", _rename)
	_rename_status = Label.new()
	_rename_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_rename_status.hide()
	_rename_row.add_child(_rename_status)
	_resume = _button(box, "Resume", close)
	_resume.theme_type_variation = "PrimaryButton"
	_leave = _button(box, "Disconnect", func() -> void:
		Net.leave()
		close())
	_button(box, "Quit", _quit).theme_type_variation = "DangerButton"
	return center


func _graphics_tab() -> Control:
	var grid := _grid()
	_heading(grid, "Display")
	_row(grid, "Display mode", _choice("display/window_mode", [
		["Windowed", Window.MODE_WINDOWED], ["Borderless fullscreen", Window.MODE_FULLSCREEN],
		["Exclusive fullscreen", Window.MODE_EXCLUSIVE_FULLSCREEN],
	]))
	_resolution = OptionButton.new()
	_resolution.item_selected.connect(func(i: int) -> void:
		settings.set_value("display/resolution", _resolution.get_item_metadata(i)))
	_row(grid, "Resolution", _resolution,
		"The window's size. Fullscreen always uses the screen's; lower the render scale instead.")
	_row(grid, "V-sync", _choice("display/vsync", [
		["Off", DisplayServer.VSYNC_DISABLED], ["On", DisplayServer.VSYNC_ENABLED],
		["Adaptive", DisplayServer.VSYNC_ADAPTIVE],
	]), "Adaptive waits for the screen only when the game keeps up with it.")
	var limits := []
	for fps in MAX_FPS:
		limits.append(["Unlimited" if fps == 0 else "%d fps" % fps, fps])
	_row(grid, "Frame rate limit", _choice("display/max_fps", limits))
	_row(grid, "Field of view", _slider("display/fov", 60, 110, 1, _fov_text),
		"How far the view reaches top to bottom when not zoomed.")
	_third_person = _check("display/third_person")
	_row(grid, "Third person", _third_person,
		"See yourself from behind on foot. Zooming looks through your own eyes.")
	_row(grid, "Frame and network stats", _check("display/show_stats"))

	_heading(grid, "Quality")
	_row(grid, "Render scale", _slider("display/render_scale", 0.5, 2.0, 0.05,
		func(v: float) -> String: return "%d%%" % roundi(v * 100)),
		"Draws the 3D view at this much of the window's size. Lower is faster; over 100% is sharper.")
	_row(grid, "Upscaling", _choice("display/upscaler", [
		["Bilinear", Viewport.SCALING_3D_MODE_BILINEAR], ["AMD FSR 1", Viewport.SCALING_3D_MODE_FSR],
		["AMD FSR 2", Viewport.SCALING_3D_MODE_FSR2],
	]), "How a render scale under 100% is stretched to the window. FSR 2 also smooths edges, like TAA.")
	_row(grid, "MSAA", _choice("display/msaa", [
		["Off", Viewport.MSAA_DISABLED], ["2x", Viewport.MSAA_2X], ["4x", Viewport.MSAA_4X],
		["8x", Viewport.MSAA_8X],
	]), "Smooths the edges of shapes. Maps are flat-coloured boxes, so this does the most.")
	_row(grid, "Post-process AA", _choice("display/screen_aa", [
		["Off", Viewport.SCREEN_SPACE_AA_DISABLED], ["FXAA", Viewport.SCREEN_SPACE_AA_FXAA],
		["SMAA", Viewport.SCREEN_SPACE_AA_SMAA],
	]), "Smooths every edge on screen after drawing, softening the picture a little.")
	_row(grid, "TAA", _check("display/taa"), "Smooths edges over several frames. Blurs a little in motion.")
	_row(grid, "Shadows", _choice("display/shadows", [["Off", 0], ["Low", 1], ["Medium", 2], ["High", 3]]))
	_row(grid, "Gore", _slider("display/gore", 0.0, 2.0, 0.1,
		func(v: float) -> String: return "Off" if v <= 0.0 else "%d%%" % roundi(v * 100)),
		"How much blood and how many gibs fly from hits and kills.")
	return grid


func _sound_tab() -> Control:
	var grid := _grid()
	_row(grid, "Volume", _slider("audio/volume", 0.0, 1.0, 0.05,
		func(v: float) -> String: return "Off" if v <= 0.0 else "%d%%" % roundi(v * 100)))
	return grid


func _keys_tab() -> Control:
	var box := VBoxContainer.new()
	var grid := _grid()
	box.add_child(grid)
	_row(grid, "Sensitivity", _slider("mouse/sensitivity", 0.1, 5.0, 0.05,
		func(v: float) -> String: return "%.2fx" % v))
	_row(grid, "Invert looking up and down", _check("mouse/invert_y"))
	_row(grid, "Toggle crouch", _check("mouse/toggle_crouch"), "Press crouch once to crouch, again to stand.")
	_row(grid, "Toggle zoom", _check("mouse/toggle_zoom"), "Press zoom once to zoom in, again to zoom out.")
	_heading(grid, "Bindings")
	box.add_child(_bindings(Controls.KEYS))
	_button(box, "Reset bindings", _reset_bindings.bind(Controls.KEYS))
	return box


func _pad_tab() -> Control:
	var box := VBoxContainer.new()
	var grid := _grid()
	box.add_child(grid)
	_row(grid, "Look speed", _slider("gamepad/look_speed", 0.25, 3.0, 0.05,
		func(v: float) -> String: return "%.2fx" % v))
	_row(grid, "Invert looking up and down", _check("gamepad/invert_y"))
	_row(grid, "Stick dead zone", _slider("gamepad/deadzone", 0.05, 0.5, 0.01,
		func(v: float) -> String: return "%d%%" % roundi(v * 100)),
		"How far a stick moves before it counts.")
	_heading(grid, "Bindings")
	var note := Label.new()
	note.text = "The left stick moves and steers; the right stick looks. On a button, sprint lasts until you stop going forward, and crouch until you press it again."
	note.autowrap_mode = TextServer.AUTOWRAP_WORD
	note.custom_minimum_size.x = 600
	box.add_child(note)
	box.add_child(_bindings(Controls.PAD))
	_button(box, "Reset bindings", _reset_bindings.bind(Controls.PAD))
	return box


## A row per action in Controls.NAMES (on a gamepad, those that aren't
## sticks) with a button per slot: two for keys and mouse, one for a pad.
func _bindings(device: int) -> GridContainer:
	var grid := GridContainer.new()
	grid.columns = 3 if device == Controls.KEYS else 2
	for action: String in Controls.NAMES:
		if device == Controls.PAD and action in Controls.STICK_ACTIONS:
			continue
		var label := Label.new()
		label.text = Controls.NAMES[action]
		label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		grid.add_child(label)
		for slot in grid.columns - 1:
			var button := Button.new()
			button.theme_type_variation = "FieldButton"
			button.custom_minimum_size.x = 180
			button.tooltip_text = "Click, then press what to bind. Right-click to clear."
			button.pressed.connect(_start_capture.bind(button, action, device, slot))
			button.gui_input.connect(_clear_binding.bind(action, device, slot))
			grid.add_child(button)
			_binding_buttons.append([button, action, device, slot])
	return grid


func _fit_panel() -> void:
	var room := get_viewport().get_visible_rect().size - Vector2(32, 32)
	_panel.custom_minimum_size = PANEL_SIZE.min(room)


func _scroll(content: Control) -> ScrollContainer:
	var scroll := ScrollContainer.new()
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	content.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.add_child(content)
	return scroll


func _grid() -> GridContainer:
	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("h_separation", 16)
	grid.add_theme_constant_override("v_separation", 8)
	return grid


## A section heading, like the admin page's: "> DISPLAY", with room above.
func _heading(grid: GridContainer, text: String) -> void:
	var label := Label.new()
	label.theme_type_variation = "Heading"
	label.text = "> " + text.to_upper()
	if grid.get_child_count() > 0:
		label.custom_minimum_size.y = 48
		label.vertical_alignment = VERTICAL_ALIGNMENT_BOTTOM
	grid.add_child(label)
	grid.add_child(Control.new())


func _row(grid: GridContainer, text: String, control: Control, tip := "") -> void:
	var label := Label.new()
	label.text = text
	label.tooltip_text = tip
	label.mouse_filter = Control.MOUSE_FILTER_PASS
	label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	grid.add_child(label)
	control.tooltip_text = tip
	control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	grid.add_child(control)


func _button(parent: Control, text: String, action: Callable) -> Button:
	var button := Button.new()
	button.text = text
	button.pressed.connect(action)
	parent.add_child(button)
	return button


func _choice(key: String, options: Array) -> OptionButton:
	var button := OptionButton.new()
	for option in options:
		button.add_item(option[0])
		button.set_item_metadata(button.item_count - 1, option[1])
		if option[1] == settings.get_value(key):
			button.select(button.item_count - 1)
	button.item_selected.connect(func(i: int) -> void: settings.set_value(key, button.get_item_metadata(i)))
	return button


## A slider for `key` with its value beside it, as `text` puts it.
func _slider(key: String, from: float, to: float, step: float, text: Callable) -> Control:
	var row := HBoxContainer.new()
	var slider := HSlider.new()
	slider.min_value = from
	slider.max_value = to
	slider.step = step
	slider.value = settings.get_value(key)
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(slider)
	var label := Label.new()
	label.custom_minimum_size.x = 160
	label.text = text.call(slider.value)
	row.add_child(label)
	slider.value_changed.connect(func(v: float) -> void:
		label.text = text.call(v)
		settings.set_value(key, v))
	return row


## A check box for `key`. It says On or Off, since Godot's empty box hardly
## shows on a dark page.
func _check(key: String) -> CheckBox:
	var box := CheckBox.new()
	box.button_pressed = settings.get_value(key)
	box.text = "On" if box.button_pressed else "Off"
	box.toggled.connect(func(on: bool) -> void:
		box.text = "On" if on else "Off"
		settings.set_value(key, on))
	return box
