extends Node3D
## Step 2 client: a connect screen, then a flat arena with one capsule per
## player at the latest snapshot position. There's no prediction or
## interpolation yet (step 3), so your own movement lags by one round trip
## plus up to one tick, and remote players step at 30 Hz.
##
## Auto-connect from the command line:
##   godot --path client -- --connect 127.0.0.1:7777 --name ada

const P := preload("res://net/protocol.gd")

const EYE_HEIGHT := 1.6
const CAPSULE_RADIUS := 0.4
const CAPSULE_HEIGHT := 1.8
const MOUSE_SENSITIVITY := 0.0025

var _yaw := 0.0
var _pitch := 0.0
var _own_pos := Vector3.ZERO
var _capsules := {}  # player_id -> Node3D
var _last_tick := 0
var _last_ack := 0
var _reject_reason := 0

var _camera: Camera3D
var _menu: Control
var _address: LineEdit
var _name: LineEdit
var _status: Label
var _hud: Label


func _ready() -> void:
    _setup_input_map()
    _build_world()
    _build_ui()
    Net.welcomed.connect(_on_welcomed)
    Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
    Net.player_joined.connect(_on_player_joined)
    Net.player_left.connect(_on_player_left)
    Net.snapshot_received.connect(_on_snapshot)
    Net.disconnected.connect(_on_disconnected)
    _apply_cmdline()


func _unhandled_input(event: InputEvent) -> void:
    if Net.state != Net.State.JOINED:
        return
    var captured := Input.mouse_mode == Input.MOUSE_MODE_CAPTURED
    if event is InputEventMouseMotion and captured:
        _yaw = wrapf(_yaw - event.relative.x * MOUSE_SENSITIVITY, -PI, PI)
        _pitch = clampf(_pitch - event.relative.y * MOUSE_SENSITIVITY, -P.MAX_PITCH, P.MAX_PITCH)
    elif event.is_action_pressed("ui_cancel"):
        Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
    elif event is InputEventMouseButton and event.pressed and not captured:
        Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _physics_process(_delta: float) -> void:
    if Net.state != Net.State.JOINED:
        return
    var move := Vector2.ZERO
    if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        move = Input.get_vector("move_left", "move_right", "move_back", "move_forward")
    Net.send_input(move, _yaw, _pitch)


func _process(_delta: float) -> void:
    _camera.position = _own_pos + Vector3.UP * EYE_HEIGHT
    _camera.rotation = Vector3(_pitch, _yaw, 0.0)
    if Net.state == Net.State.JOINED:
        _hud.text = "player %d  tick %d  ack %d  rtt %d ms  players %d" % [
            Net.player_id, _last_tick, _last_ack, Net.rtt_ms(), _capsules.size()]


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
    var err := Net.connect_to_server(host, port, _name.text)
    _status.text = "connecting to %s:%d..." % [host, port] if err == OK else "connect failed: %s" % error_string(err)


func _on_welcomed(_player_id: int) -> void:
    _menu.hide()
    _hud.show()
    _status.text = ""
    Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _on_player_joined(id: int, player_name: String) -> void:
    _capsule(id).get_node("Label").text = player_name


func _on_player_left(id: int) -> void:
    if _capsules.has(id):
        _capsules[id].queue_free()
        _capsules.erase(id)


func _on_snapshot(tick: int, last_input_seq: int, entities: Array) -> void:
    _last_tick = tick
    _last_ack = last_input_seq
    for e in entities:
        var c := _capsule(e.player_id)
        c.position = e.pos
        c.rotation.y = e.yaw
        if e.player_id == Net.player_id:
            _own_pos = e.pos


func _on_disconnected() -> void:
    for c in _capsules.values():
        c.queue_free()
    _capsules.clear()
    _own_pos = Vector3.ZERO
    Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
    _hud.hide()
    _menu.show()
    if _reject_reason != 0:
        _status.text = "rejected: %s" % P.reject_text(_reject_reason)
    else:
        _status.text = "disconnected"


## Returns the capsule for a player, creating it on first use. Your own
## capsule is hidden because the camera sits inside it.
func _capsule(id: int) -> Node3D:
    if _capsules.has(id):
        return _capsules[id]
    var root := Node3D.new()
    var mesh := MeshInstance3D.new()
    var capsule := CapsuleMesh.new()
    capsule.radius = CAPSULE_RADIUS
    capsule.height = CAPSULE_HEIGHT
    mesh.mesh = capsule
    mesh.position.y = CAPSULE_HEIGHT / 2
    var mat := StandardMaterial3D.new()
    mat.albedo_color = Color.from_hsv(float(id) / P.MAX_PLAYERS, 0.6, 0.9)
    mesh.material_override = mat
    root.add_child(mesh)
    # A nose so you can see which way remote players face (-Z).
    var nose := MeshInstance3D.new()
    var box := BoxMesh.new()
    box.size = Vector3(0.15, 0.15, 0.3)
    nose.mesh = box
    nose.position = Vector3(0, EYE_HEIGHT, -CAPSULE_RADIUS)
    root.add_child(nose)
    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = CAPSULE_HEIGHT + 0.3
    label.text = "player %d" % id
    root.add_child(label)
    root.visible = id != Net.player_id
    add_child(root)
    _capsules[id] = root
    return root


func _setup_input_map() -> void:
    var keys := {"move_forward": KEY_W, "move_back": KEY_S, "move_left": KEY_A, "move_right": KEY_D}
    for action in keys:
        if InputMap.has_action(action):
            continue
        InputMap.add_action(action)
        var ev := InputEventKey.new()
        ev.physical_keycode = keys[action]
        InputMap.action_add_event(action, ev)


func _build_world() -> void:
    var env := Environment.new()
    env.background_mode = Environment.BG_SKY
    env.sky = Sky.new()
    env.sky.sky_material = ProceduralSkyMaterial.new()
    var world_env := WorldEnvironment.new()
    world_env.environment = env
    add_child(world_env)

    var sun := DirectionalLight3D.new()
    sun.rotation = Vector3(deg_to_rad(-50), deg_to_rad(30), 0)
    sun.shadow_enabled = true
    add_child(sun)

    # 1 m checkerboard so movement is easy to see.
    var img := Image.create(2, 2, false, Image.FORMAT_RGB8)
    img.fill(Color(0.35, 0.37, 0.4))
    img.set_pixel(0, 0, Color(0.5, 0.52, 0.55))
    img.set_pixel(1, 1, Color(0.5, 0.52, 0.55))
    var floor_mat := StandardMaterial3D.new()
    floor_mat.albedo_texture = ImageTexture.create_from_image(img)
    floor_mat.texture_filter = BaseMaterial3D.TEXTURE_FILTER_NEAREST
    floor_mat.uv1_scale = Vector3(P.ARENA_HALF_SIZE, P.ARENA_HALF_SIZE, 1)
    var plane := PlaneMesh.new()
    plane.size = Vector2.ONE * P.ARENA_HALF_SIZE * 2
    var floor_mesh := MeshInstance3D.new()
    floor_mesh.mesh = plane
    floor_mesh.material_override = floor_mat
    add_child(floor_mesh)

    _camera = Camera3D.new()
    add_child(_camera)


func _build_ui() -> void:
    var layer := CanvasLayer.new()
    add_child(layer)

    _hud = Label.new()
    _hud.position = Vector2(8, 8)
    _hud.hide()
    layer.add_child(_hud)

    var center := CenterContainer.new()
    center.set_anchors_preset(Control.PRESET_FULL_RECT)
    layer.add_child(center)
    _menu = center
    var box := VBoxContainer.new()
    box.custom_minimum_size.x = 320
    center.add_child(box)

    var title := Label.new()
    title.text = "lan-fps"
    title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
    box.add_child(title)
    _address = LineEdit.new()
    _address.placeholder_text = "server address (host:port)"
    _address.text = "127.0.0.1:%d" % P.DEFAULT_PORT
    box.add_child(_address)
    _name = LineEdit.new()
    _name.placeholder_text = "name"
    _name.max_length = P.MAX_NAME_BYTES
    _name.text = OS.get_environment("USER").left(P.MAX_NAME_BYTES)
    box.add_child(_name)
    var button := Button.new()
    button.text = "Connect"
    button.pressed.connect(_on_connect_pressed)
    box.add_child(button)
    _status = Label.new()
    _status.autowrap_mode = TextServer.AUTOWRAP_WORD
    box.add_child(_status)


func _apply_cmdline() -> void:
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
        i += 2
    if auto:
        _on_connect_pressed()
