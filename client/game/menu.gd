extends CanvasLayer
## The connect screen: server address, name and colour, Connect, Spectate,
## Settings and Quit buttons, and a status line. It connects through Net itself,
## hides once welcomed, and comes back saying why when the connection ends.
## The colour picked here is remembered between runs, and so are the name
## and address last connected to by hand.

signal settings_pressed

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")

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
var _reject_reason := 0
var _spectate := false


func _ready() -> void:
	_build()
	Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
	Net.welcomed.connect(_on_welcomed)
	Net.disconnected.connect(_on_disconnected)


## Fills in the form from the command line (--connect HOST:PORT, --name,
## --colour RRGGBB, --spectate) and connects straight away if given a server.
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
	var err := Net.connect_to_server(host, port, _name.text, colour, _spectate)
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
	_address.text = settings.get_value("player/address")
	if _address.text.is_empty():
		_address.text = "127.0.0.1:%d" % P.DEFAULT_PORT
	box.add_child(_address)
	_name = LineEdit.new()
	_name.placeholder_text = "name"
	_name.max_length = P.MAX_NAME_BYTES
	var user: String = settings.get_value("player/name")
	if user.is_empty():
		user = OS.get_environment("USER")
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
	var saved: int = settings.get_value("player/colour")
	if saved >= 0:
		_colour_picker.color = Models.colour(saved)
		_colour_chosen = true
	_colour_picker.color_changed.connect(func(_c: Color) -> void: _remember_colour())
	colour_row.add_child(_colour_picker)
	box.add_child(colour_row)
	var join_row := HBoxContainer.new()
	box.add_child(join_row)
	for b in [["Connect", false, "Join the game."], ["Spectate", true, "Watch without playing."]]:
		var button := Button.new()
		button.text = b[0]
		button.tooltip_text = b[2]
		button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		button.pressed.connect(_on_connect_button.bind(b[1]))
		join_row.add_child(button)
	var row := HBoxContainer.new()
	box.add_child(row)
	for b in [["Settings", settings_pressed.emit], ["Quit", _quit]]:
		var other := Button.new()
		other.text = b[0]
		other.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		other.pressed.connect(b[1])
		row.add_child(other)
	_status = Label.new()
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD
	box.add_child(_status)


func _quit() -> void:
	settings.write()
	get_tree().quit()
