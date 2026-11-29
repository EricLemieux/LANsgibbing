extends Node3D
## Game client: a connect screen, then a flat arena. Your own player is
## predicted locally and reconciled against snapshots. Remote players render
## DELAY_TICKS in the past, interpolated between snapshots. The server decides
## all hits; the local tracer is only a visual.
##
## Auto-connect from the command line:
##   godot --path client -- --connect 127.0.0.1:7777 --name ada

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")
const Prediction := preload("res://game/prediction.gd")
const Interpolation := preload("res://game/interpolation.gd")

const MOUSE_SENSITIVITY := 0.0025
const KILL_FEED_SECONDS := 4.0
const TRACER_SECONDS := 0.12
## Where your own tracer starts, relative to the camera, so it isn't a dot.
const MUZZLE_OFFSET := Vector3(0.25, -0.2, -0.3)

var _yaw := 0.0
var _pitch := 0.0
var _prediction := Prediction.new()
var _interp := Interpolation.new()
## Mirrors the server's per-input cooldown so the local tracer fires in step.
var _fire_cooldown := 0
var _health := P.MAX_HEALTH
var _names := {}  # player_id -> String
var _capsules := {}  # player_id -> Node3D
var _last_tick := 0
var _last_ack := 0
var _reject_reason := 0
var _has_snapshot := false

var _camera: Camera3D
var _menu: Control
var _address: LineEdit
var _name: LineEdit
var _status: Label
var _hud: Control
var _hud_stats: Label
var _health_label: Label
var _hit_marker: Label
var _damage_flash: ColorRect
var _death_label: Label
var _kill_feed: VBoxContainer


func _ready() -> void:
    _setup_input_map()
    _build_world()
    _build_ui()
    Net.welcomed.connect(_on_welcomed)
    Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
    Net.player_joined.connect(_on_player_joined)
    Net.player_left.connect(_on_player_left)
    Net.snapshot_received.connect(_on_snapshot)
    Net.shot_fired.connect(_on_shot_fired)
    Net.killed.connect(_on_killed)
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
        get_viewport().set_input_as_handled()


func _physics_process(_delta: float) -> void:
    if Net.state != Net.State.JOINED or not _has_snapshot:
        return
    var move := Vector2.ZERO
    var buttons := 0
    if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        move = Input.get_vector("move_left", "move_right", "move_back", "move_forward")
        if Input.is_action_pressed("jump"):
            buttons |= P.BTN_JUMP
        if Input.is_action_pressed("fire"):
            buttons |= P.BTN_FIRE
    var seq := Net.send_input(move, _yaw, _pitch, buttons)
    _prediction.apply(seq, move, _yaw, buttons)

    # Same order as step_player on the server: count down, then fire.
    _fire_cooldown = maxi(_fire_cooldown - 1, 0)
    if buttons & P.BTN_FIRE and _fire_cooldown == 0 and _prediction.state.alive:
        _fire_cooldown = P.FIRE_INTERVAL_TICKS
        _local_tracer()


func _process(delta: float) -> void:
    _interp.advance(delta)
    _camera.position = _prediction.render_pos() + Vector3.UP * P.EYE_HEIGHT
    _camera.rotation = Vector3(_pitch, _yaw, 0.0)

    for id in _capsules:
        if id == Net.player_id:
            continue
        var c: Node3D = _capsules[id]
        var s := _interp.sample(id)
        c.visible = not s.is_empty()
        if s.is_empty():
            continue
        c.position = s.pos
        c.rotation = Vector3(0.0, s.yaw, 0.0 if s.alive else PI / 2)

    if Net.state == Net.State.JOINED:
        _hud_stats.text = "player %d  tick %d  ack %d  rtt %d ms  players %d\npred error %.1f cm (max %.1f, %d misses)" % [
            Net.player_id, _last_tick, _last_ack, Net.rtt_ms(), _capsules.size(),
            _prediction.last_error * 100, _prediction.max_error * 100, _prediction.mispredictions]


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
    _has_snapshot = false
    _fire_cooldown = 0
    Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _on_player_joined(id: int, player_name: String) -> void:
    _names[id] = player_name
    _capsule(id).get_node("Label").text = player_name


func _on_player_left(id: int) -> void:
    _names.erase(id)
    if _capsules.has(id):
        _capsules[id].queue_free()
        _capsules.erase(id)


func _on_snapshot(tick: int, last_input_seq: int, entities: Array) -> void:
    _last_tick = tick
    _last_ack = last_input_seq
    _interp.push(tick, entities)
    for e in entities:
        _capsule(e.player_id)
        if e.player_id != Net.player_id:
            continue
        if not _has_snapshot:
            _has_snapshot = true
            _prediction.reset(e.pos, e.alive)
        else:
            _prediction.reconcile(e.pos, e.vel_y, e.alive, last_input_seq)
        if e.health < _health:
            _flash_damage()
        _health = e.health
        _health_label.text = "%d HP" % _health
        if e.alive:
            _death_label.hide()


func _on_shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int) -> void:
    if shooter == Net.player_id:
        # Our own tracer was drawn when we fired; only confirm hits.
        if hit >= 0:
            _hit_marker.modulate.a = 1.0
            create_tween().tween_property(_hit_marker, "modulate:a", 0.0, 0.25)
        return
    _spawn_tracer(origin, end, Color(1.0, 0.85, 0.4))


func _on_killed(killer: int, victim: int) -> void:
    var line := Label.new()
    line.text = "%s killed %s" % [_names.get(killer, "?"), _names.get(victim, "?")]
    line.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
    if killer == Net.player_id or victim == Net.player_id:
        line.add_theme_color_override("font_color", Color(1.0, 0.9, 0.3))
    _kill_feed.add_child(line)
    get_tree().create_timer(KILL_FEED_SECONDS).timeout.connect(line.queue_free)
    if victim == Net.player_id:
        _death_label.text = "killed by %s\nrespawning..." % _names.get(killer, "?")
        _death_label.show()


func _on_disconnected() -> void:
    for c in _capsules.values():
        c.queue_free()
    _capsules.clear()
    _names.clear()
    _interp.clear()
    _prediction.reset(Vector3.ZERO, true)
    _has_snapshot = false
    Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
    _hud.hide()
    _menu.show()
    if _reject_reason != 0:
        _status.text = "rejected: %s" % P.reject_text(_reject_reason)
    else:
        _status.text = "disconnected"


func _local_tracer() -> void:
    # The newest predicted position is where the server will fire from.
    var eye := _prediction.state.pos + Vector3.UP * P.EYE_HEIGHT
    var dir := Movement.aim_dir(_yaw, _pitch)
    var dist := P.WEAPON_RANGE
    if dir.y < 0.0:
        dist = minf(dist, -eye.y / dir.y)
    var aim := Basis.from_euler(Vector3(_pitch, _yaw, 0.0))
    _spawn_tracer(eye + aim * MUZZLE_OFFSET, eye + dir * dist, Color(1.0, 1.0, 0.7))


func _spawn_tracer(from: Vector3, to: Vector3, color: Color) -> void:
    var mat := StandardMaterial3D.new()
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    mat.albedo_color = color
    var im := ImmediateMesh.new()
    im.surface_begin(Mesh.PRIMITIVE_LINES, mat)
    im.surface_add_vertex(from)
    im.surface_add_vertex(to)
    im.surface_end()
    var line := MeshInstance3D.new()
    line.mesh = im
    line.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
    add_child(line)
    var tween := create_tween()
    tween.tween_property(mat, "albedo_color:a", 0.0, TRACER_SECONDS)
    tween.tween_callback(line.queue_free)


func _flash_damage() -> void:
    _damage_flash.color.a = 0.35
    create_tween().tween_property(_damage_flash, "color:a", 0.0, 0.3)


## Returns the capsule for a player, creating it on first use. Your own
## capsule is hidden because the camera sits inside it.
func _capsule(id: int) -> Node3D:
    if _capsules.has(id):
        return _capsules[id]
    var root := Node3D.new()
    var mesh := MeshInstance3D.new()
    var capsule := CapsuleMesh.new()
    capsule.radius = P.CAPSULE_RADIUS
    capsule.height = P.CAPSULE_HEIGHT
    mesh.mesh = capsule
    mesh.position.y = P.CAPSULE_HEIGHT / 2
    var mat := StandardMaterial3D.new()
    mat.albedo_color = Color.from_hsv(float(id) / P.MAX_PLAYERS, 0.6, 0.9)
    mesh.material_override = mat
    root.add_child(mesh)
    # A nose so you can see which way remote players face (-Z).
    var nose := MeshInstance3D.new()
    var box := BoxMesh.new()
    box.size = Vector3(0.15, 0.15, 0.3)
    nose.mesh = box
    nose.position = Vector3(0, P.EYE_HEIGHT, -P.CAPSULE_RADIUS)
    root.add_child(nose)
    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = P.CAPSULE_HEIGHT + 0.3
    label.text = _names.get(id, "player %d" % id)
    root.add_child(label)
    root.visible = false  # _process shows remote capsules once sampled
    add_child(root)
    _capsules[id] = root
    return root


func _setup_input_map() -> void:
    var keys := {
        "move_forward": KEY_W, "move_back": KEY_S, "move_left": KEY_A, "move_right": KEY_D, "jump": KEY_SPACE,
    }
    for action in keys:
        if InputMap.has_action(action):
            continue
        InputMap.add_action(action)
        var ev := InputEventKey.new()
        ev.physical_keycode = keys[action]
        InputMap.action_add_event(action, ev)
    if not InputMap.has_action("fire"):
        InputMap.add_action("fire")
        var click := InputEventMouseButton.new()
        click.button_index = MOUSE_BUTTON_LEFT
        InputMap.action_add_event("fire", click)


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

    _hud = Control.new()
    _hud.set_anchors_preset(Control.PRESET_FULL_RECT)
    _hud.mouse_filter = Control.MOUSE_FILTER_IGNORE
    _hud.hide()
    layer.add_child(_hud)

    _damage_flash = ColorRect.new()
    _damage_flash.set_anchors_preset(Control.PRESET_FULL_RECT)
    _damage_flash.color = Color(0.8, 0.0, 0.0, 0.0)
    _damage_flash.mouse_filter = Control.MOUSE_FILTER_IGNORE
    _hud.add_child(_damage_flash)

    _hud_stats = Label.new()
    _hud_stats.position = Vector2(8, 8)
    _hud.add_child(_hud_stats)

    var crosshair := _centered_label("+")
    _hud.add_child(crosshair)
    _hit_marker = _centered_label("x")
    _hit_marker.add_theme_color_override("font_color", Color(1.0, 0.3, 0.3))
    _hit_marker.add_theme_font_size_override("font_size", 28)
    _hit_marker.modulate.a = 0.0
    _hud.add_child(_hit_marker)

    _death_label = _centered_label("")
    _death_label.add_theme_font_size_override("font_size", 32)
    _death_label.position.y -= 80
    _death_label.hide()
    _hud.add_child(_death_label)

    _health_label = Label.new()
    _health_label.set_anchors_preset(Control.PRESET_BOTTOM_LEFT)
    _health_label.position += Vector2(16, -48)
    _health_label.add_theme_font_size_override("font_size", 28)
    _hud.add_child(_health_label)

    _kill_feed = VBoxContainer.new()
    _kill_feed.set_anchors_preset(Control.PRESET_TOP_RIGHT)
    _kill_feed.grow_horizontal = Control.GROW_DIRECTION_BEGIN
    _kill_feed.position += Vector2(-8, 8)
    _hud.add_child(_kill_feed)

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


func _centered_label(text: String) -> Label:
    var label := Label.new()
    label.text = text
    label.set_anchors_preset(Control.PRESET_FULL_RECT)
    label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
    label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
    label.mouse_filter = Control.MOUSE_FILTER_IGNORE
    return label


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
