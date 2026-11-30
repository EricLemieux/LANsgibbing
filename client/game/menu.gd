extends CanvasLayer
## The connect screen: server address, name and colour, a Connect button
## and a status line. It connects through Net itself, hides once welcomed,
## and comes back saying why when the connection ends. The colour picked
## here is remembered between runs.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## Remembers the colour picked in the menu between runs.
const SETTINGS_PATH := "user://settings.cfg"

var _root: Control
var _address: LineEdit
var _name: LineEdit
var _colour_picker: ColorPickerButton
## False until a colour is picked, loaded from settings, or given on the
## command line. Until then the server chooses (saved colour or default).
var _colour_chosen := false
var _status: Label
var _reject_reason := 0


func _ready() -> void:
	_build()
	Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
	Net.welcomed.connect(_on_welcomed)
	Net.disconnected.connect(_on_disconnected)


## Fills in the form from the command line (--connect HOST:PORT, --name,
## --colour RRGGBB) and connects straight away if given a server.
func apply_cmdline() -> void:
	var args := OS.get_cmdline_user_args()
	var i := 0
	var auto := false
	while i < args.size() - 1:
		match args[i]:
			"--connect":
				_address.text = args[i + 1]
				auto = true
			"--name":
				_name.text = args[i + 1]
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
			_status.text = "bad port %s" % parts[1]
			return
		port = parts[1].to_int()
	_reject_reason = 0
	var colour := Models.rgb(_colour_picker.color) if _colour_chosen else P.NO_COLOUR
	var err := Net.connect_to_server(host, port, _name.text, colour)
	_status.text = "connecting to %s:%d..." % [host, port] if err == OK else "connect failed: %s" % error_string(err)


func _on_welcomed(_player_id: int) -> void:
	_root.hide()
	_status.text = ""


func _on_disconnected() -> void:
	_root.show()
	if _reject_reason != 0:
		_status.text = "rejected: %s" % P.reject_text(_reject_reason)
	elif not Net.error.is_empty():
		_status.text = Net.error
	else:
		_status.text = "disconnected"


func _remember_colour() -> void:
	_colour_chosen = true
	var cfg := ConfigFile.new()
	cfg.load(SETTINGS_PATH)  # Missing on first run; that's fine.
	cfg.set_value("player", "colour", Models.rgb(_colour_picker.color))
	cfg.save(SETTINGS_PATH)


func _build() -> void:
	var center := CenterContainer.new()
	center.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(center)
	_root = center
	var box := VBoxContainer.new()
	box.custom_minimum_size.x = 320
	center.add_child(box)

	var title := Label.new()
	# Release builds stamp application/config/version (see `just release`).
	var version: String = ProjectSettings.get_setting("application/config/version", "")
	title.text = "LANsgibbing %s" % version if not version.is_empty() else "LANsgibbing"
	title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	box.add_child(title)
	_address = LineEdit.new()
	_address.placeholder_text = "server address (host:port)"
	_address.text = "127.0.0.1:%d" % P.DEFAULT_PORT
	box.add_child(_address)
	_name = LineEdit.new()
	_name.placeholder_text = "name"
	_name.max_length = P.MAX_NAME_BYTES
	var user := OS.get_environment("USER")
	if user.is_empty():
		user = OS.get_environment("USERNAME")  # Windows
	_name.text = user.left(P.MAX_NAME_BYTES)
	box.add_child(_name)
	var colour_row := HBoxContainer.new()
	var colour_label := Label.new()
	colour_label.text = "colour"
	colour_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	colour_row.add_child(colour_label)
	_colour_picker = ColorPickerButton.new()
	_colour_picker.edit_alpha = false
	_colour_picker.custom_minimum_size = Vector2(96, 0)
	_colour_picker.color = Color(0.5, 0.5, 0.5)
	_colour_picker.tooltip_text = "Your model's colour. Until you pick one, the server uses the colour it saved for your name."
	var cfg := ConfigFile.new()
	if cfg.load(SETTINGS_PATH) == OK and cfg.has_section_key("player", "colour"):
		_colour_picker.color = Models.colour(int(cfg.get_value("player", "colour")))
		_colour_chosen = true
	_colour_picker.color_changed.connect(func(_c: Color) -> void: _remember_colour())
	colour_row.add_child(_colour_picker)
	box.add_child(colour_row)
	var button := Button.new()
	button.text = "Connect"
	button.pressed.connect(_on_connect_pressed)
	box.add_child(button)
	_status = Label.new()
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD
	box.add_child(_status)
