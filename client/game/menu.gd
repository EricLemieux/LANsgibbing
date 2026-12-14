extends CanvasLayer
## The connect screen: server address, name and colour, Connect, Spectate,
## Settings and Quit buttons, and a status line. It connects through Net itself,
## hides once welcomed, and comes back saying why when the connection ends.
## The colour picked here is remembered between runs, and so are the name
## and address last connected to by hand. Enter in either text field
## connects, and Connect has focus whenever the screen shows, for a gamepad.

signal settings_pressed

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
const UiTheme := preload("res://game/ui_theme.gd")

## main.gd sets this before adding the menu.
var settings

var _root: Control
var _address: LineEdit
var _name: LineEdit
var _colour_picker: ColorPickerButton
## False until a colour is picked, loaded from settings, or given on the
## command line. Until then the server chooses (saved colour or default).
var _colour_chosen := false
var _status: Label
var _connect: Button
var _reject_reason := 0
var _spectate := false


func _ready() -> void:
	_build()
	Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
	Net.welcomed.connect(_on_welcomed)
	Net.disconnected.connect(_on_disconnected)


## Fills in the form from the command line (--connect HOST:PORT, --name,
## --colour RRGGBB, --spectate) and connects straight away if given a server.
## --id UUID plays as someone other than the settings' player, for this run
## only, so windows that share the settings can play at once.
func apply_cmdline() -> void:
	var args := OS.get_cmdline_user_args()
	_spectate = args.has("--spectate")
	var i := 0
	var auto := false
	while i < args.size() - 1:
		if args[i] == "--spectate":
			i += 1
			continue
		match args[i]:
			"--connect":
				_address.text = args[i + 1]
				auto = true
			"--name":
				_name.text = args[i + 1]
			"--id":
				if P.uuid_bytes(args[i + 1]).is_empty():
					push_warning("--id %s isn't a UUID" % args[i + 1])
				else:
					Net.user_id = args[i + 1]
			"--colour":
				if args[i + 1].is_valid_hex_number():
					_colour_picker.color = Models.colour(args[i + 1].hex_to_int())
					_colour_chosen = true
		i += 2
	if auto:
		_on_connect_pressed()


## The server address as typed, host:port.
func address() -> String:
	return _address.text


## We changed our name in the game (from the Escape menu). The menu shows
## it, and with `remember` saves it for next time.
func set_player_name(player_name: String, remember: bool) -> void:
	_name.text = player_name
	if remember:
		settings.set_value("player/name", player_name)
		settings.write()


## The server switched our colour (0xRRGGBB), e.g. to the one saved for our
## name. The menu picks it up for next time.
func set_colour(rgb: int) -> void:
	_colour_picker.color = Models.colour(rgb)
	_remember_colour()


func _on_connect_pressed() -> void:
	var parts := _address.text.strip_edges().rsplit(":", true, 1)
	var host := parts[0]
	var port := P.DEFAULT_PORT
	if parts.size() == 2:
		if not parts[1].is_valid_int():
			_set_status("bad port %s" % parts[1], UiTheme.DANGER)
			return
		port = parts[1].to_int()
	_reject_reason = 0
	var colour := Models.rgb(_colour_picker.color) if _colour_chosen else P.NO_COLOUR
	var err := Net.connect_to_server(host, port, _name.text, colour, _spectate)
	if err == OK:
		_set_status("connecting to %s:%d..." % [host, port], UiTheme.CYAN)
	else:
		_set_status("connect failed: %s" % error_string(err), UiTheme.DANGER)


func _on_welcomed(_player_id: int) -> void:
	_root.hide()
	_set_status("", UiTheme.MUTED)


func _on_disconnected() -> void:
	_root.show()
	_connect.grab_focus()
	if _reject_reason != 0:
		_set_status("rejected: %s" % P.reject_text(_reject_reason), UiTheme.DANGER)
	elif not Net.error.is_empty():
		_set_status(Net.error, UiTheme.DANGER)
	else:
		_set_status("disconnected", UiTheme.MUTED)


func _set_status(text: String, colour: Color) -> void:
	_status.text = text
	_status.add_theme_color_override("font_color", colour)


func _remember_colour() -> void:
	_colour_chosen = true
	settings.set_value("player/colour", Models.rgb(_colour_picker.color))
	settings.write()


## Connect or Spectate pressed by hand, unlike --connect, remembers the name
## and server.
func _on_connect_button(spectate: bool) -> void:
	settings.set_value("player/name", _name.text)
	settings.set_value("player/address", _address.text)
	settings.write()
	_spectate = spectate
	_on_connect_pressed()


func _build() -> void:
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.theme = UiTheme.theme()
	add_child(_root)
	_root.add_child(UiTheme.grid_background())
	var center := CenterContainer.new()
	center.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.add_child(center)
	var panel := PanelContainer.new()
	center.add_child(panel)
	var box := VBoxContainer.new()
	box.custom_minimum_size.x = 380
	box.add_theme_constant_override("separation", 6)
	panel.add_child(box)

	var title := Label.new()
	title.theme_type_variation = "Title"
	title.text = "LANSGIBBING"
	box.add_child(title)
	var subtitle := Label.new()
	subtitle.theme_type_variation = "Caption"
	# Release builds stamp application/config/version (see `just release`).
	var version: String = ProjectSettings.get_setting("application/config/version", "")
	subtitle.text = "// connect" + ("   v%s" % version if not version.is_empty() else "")
	box.add_child(subtitle)
	box.add_child(_spacer(8))

	_address = LineEdit.new()
	_address.placeholder_text = "host:port"
	_address.text = settings.get_value("player/address")
	if _address.text.is_empty():
		_address.text = "127.0.0.1:%d" % P.DEFAULT_PORT
	_field(box, "Server address", _address)
	_name = LineEdit.new()
	_name.placeholder_text = "what others see"
	_name.max_length = P.MAX_NAME_BYTES
	var user: String = settings.get_value("player/name")
	if user.is_empty():
		user = OS.get_environment("USER")
	if user.is_empty():
		user = OS.get_environment("USERNAME")  # Windows
	_name.text = user.left(P.MAX_NAME_BYTES)
	_field(box, "Name", _name)
	for field: LineEdit in [_address, _name]:
		field.text_submitted.connect(func(_text: String) -> void: _on_connect_button(false))
	_colour_picker = ColorPickerButton.new()
	_colour_picker.theme_type_variation = "FieldButton"
	_colour_picker.edit_alpha = false
	_colour_picker.custom_minimum_size = Vector2(0, 40)
	_colour_picker.color = Color(0.5, 0.5, 0.5)
	_colour_picker.tooltip_text = "Your model's colour. Until you pick one, the server uses the colour it saved for your name."
	var saved: int = settings.get_value("player/colour")
	if saved >= 0:
		_colour_picker.color = Models.colour(saved)
		_colour_chosen = true
	_colour_picker.color_changed.connect(func(_c: Color) -> void: _remember_colour())
	_field(box, "Colour", _colour_picker)
	box.add_child(_spacer(10))

	var join_row := HBoxContainer.new()
	join_row.add_theme_constant_override("separation", 8)
	box.add_child(join_row)
	for b in [["Connect", false, "Join the game.", "PrimaryButton"], ["Spectate", true, "Watch without playing.", ""]]:
		var button := Button.new()
		button.text = b[0]
		button.tooltip_text = b[2]
		button.theme_type_variation = b[3]
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		button.pressed.connect(_on_connect_button.bind(b[1]))
		join_row.add_child(button)
		if b[1] == false:
			_connect = button
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	box.add_child(row)
	for b in [["Settings", settings_pressed.emit, ""], ["Quit", _quit, "DangerButton"]]:
		var other := Button.new()
		other.text = b[0]
		other.theme_type_variation = b[2]
		other.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		other.pressed.connect(b[1])
		row.add_child(other)
	_status = Label.new()
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD
	box.add_child(_status)
	_connect.grab_focus.call_deferred()


## A caption over `control`, which fills the width.
func _field(box: VBoxContainer, text: String, control: Control) -> void:
	var label := Label.new()
	label.theme_type_variation = "Caption"
	label.text = text.to_upper()
	box.add_child(_spacer(4))
	box.add_child(label)
	box.add_child(control)


func _spacer(height: float) -> Control:
	var gap := Control.new()
	gap.custom_minimum_size.y = height
	return gap


func _quit() -> void:
	settings.write()
	get_tree().quit()
