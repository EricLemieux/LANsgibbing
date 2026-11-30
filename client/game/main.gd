extends Node3D
## Game client: a connect screen, then the server's map. Your own player is
## predicted locally and reconciled against snapshots. Remote players render
## DELAY_TICKS in the past, interpolated between snapshots. The server decides
## all hits; the local tracer is only a visual.
##
## Auto-connect from the command line (--colour is optional, RRGGBB hex):
##   godot --path client -- --connect 127.0.0.1:7777 --name ada --colour 3366cc

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")
const Prediction := preload("res://game/prediction.gd")
## Remembers the colour picked in the menu between runs.
const SETTINGS_PATH := "user://settings.cfg"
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
var _colours := {}  # player_id -> 0xRRGGBB, from the server
var _models := {}  # player_id -> Node3D
## Whether the latest hit on each player was a headshot, for the kill feed.
var _last_hit_headshot := {}  # player_id -> bool
var _last_tick := 0
var _last_ack := 0
var _reject_reason := 0
var _has_snapshot := false
var _map_node: Node3D
var _scores: Array = []  # rows from the latest Scoreboard
var _phase := P.PHASE_PLAYING
var _phase_ends_at := 0
var _score_limit := 0
var _winner := -1

var _camera: Camera3D
var _menu: Control
var _address: LineEdit
var _name: LineEdit
var _colour_picker: ColorPickerButton
## False until a colour is picked, loaded from settings, or given on the
## command line. Until then the server chooses (saved colour or default).
var _colour_chosen := false
var _status: Label
var _hud: Control
var _hud_stats: Label
var _health_label: Label
var _hit_marker: Label
var _damage_flash: ColorRect
var _death_label: Label
var _kill_feed: VBoxContainer
var _match_label: Label
var _banner: Label
var _scoreboard_panel: PanelContainer
var _scoreboard_grid: GridContainer


func _ready() -> void:
    _setup_input_map()
    _build_world()
    _build_ui()
    Net.welcomed.connect(_on_welcomed)
    Net.rejected.connect(func(reason: int) -> void: _reject_reason = reason)
    Net.player_joined.connect(_on_player_joined)
    Net.player_colour.connect(_on_player_colour)
    Net.player_left.connect(_on_player_left)
    Net.snapshot_received.connect(_on_snapshot)
    Net.shot_fired.connect(_on_shot_fired)
    Net.killed.connect(_on_killed)
    Net.map_loaded.connect(_on_map_loaded)
    Net.spawned.connect(_on_spawned)
    Net.scoreboard.connect(_on_scoreboard)
    Net.match_state.connect(_on_match_state)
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
    if Net.state != Net.State.JOINED or Net.map == null or not _has_snapshot:
        return
    var move := Vector2.ZERO
    var buttons := 0
    if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        move = Input.get_vector("move_left", "move_right", "move_back", "move_forward")
        if Input.is_action_pressed("jump"):
            buttons |= P.BTN_JUMP
        if Input.is_action_pressed("fire"):
            buttons |= P.BTN_FIRE
    # The server rewinds other players to the tick we're drawing them at, so
    # shots land where they looked like they did.
    var seq := Net.send_input(move, _yaw, _pitch, buttons, _interp.render_tick)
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

    for id in _models:
        if id == Net.player_id:
            continue
        var c: Node3D = _models[id]
        var s := _interp.sample(id)
        c.visible = not s.is_empty()
        if s.is_empty():
            continue
        c.position = s.pos
        c.rotation = Vector3(0.0, s.yaw, 0.0 if s.alive else PI / 2)

    if Net.state == Net.State.JOINED:
        _update_match_hud()
        _hud_stats.text = "player %d  tick %d  ack %d  rtt %d ms  players %d\npred error %.1f cm (max %.1f, %d misses)" % [
            Net.player_id, _last_tick, _last_ack, Net.rtt_ms(), _models.size(),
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
    var colour := _colour_to_int(_colour_picker.color) if _colour_chosen else P.NO_COLOUR
    var err := Net.connect_to_server(host, port, _name.text, colour)
    _status.text = "connecting to %s:%d..." % [host, port] if err == OK else "connect failed: %s" % error_string(err)


func _on_welcomed(_player_id: int) -> void:
    _menu.hide()
    _hud.show()
    _status.text = ""
    _has_snapshot = false
    _fire_cooldown = 0
    Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _on_player_joined(id: int, player_name: String, colour: int) -> void:
    _names[id] = player_name
    _set_colour(id, colour)
    _model(id).get_node("Label").text = player_name


## The server switched a player's colour, e.g. to the one saved for their
## name. When it's ours, the menu picks it up for next time.
func _on_player_colour(id: int, colour: int) -> void:
    _set_colour(id, colour)
    if id == Net.player_id:
        _colour_picker.color = _int_to_colour(colour)
        _remember_colour()


func _set_colour(id: int, colour: int) -> void:
    _colours[id] = colour
    if _models.has(id):
        _paint(_models[id], colour)


## Colours a model: the body in the player's colour, the head a bit lighter.
func _paint(model: Node3D, colour: int) -> void:
    var c := _int_to_colour(colour)
    model.get_node("Body").material_override.albedo_color = c
    model.get_node("Nose").material_override.albedo_color = c
    model.get_node("Head").material_override.albedo_color = c.lightened(0.35)


func _remember_colour() -> void:
    _colour_chosen = true
    var cfg := ConfigFile.new()
    cfg.load(SETTINGS_PATH)  # Missing on first run; that's fine.
    cfg.set_value("player", "colour", _colour_to_int(_colour_picker.color))
    cfg.save(SETTINGS_PATH)


static func _colour_to_int(c: Color) -> int:
    return (c.r8 << 16) | (c.g8 << 8) | c.b8


static func _int_to_colour(rgb: int) -> Color:
    return Color.hex((rgb << 8) | 0xff)


func _on_player_left(id: int) -> void:
    _names.erase(id)
    if _models.has(id):
        _models[id].queue_free()
        _models.erase(id)


func _on_snapshot(tick: int, last_input_seq: int, entities: Array) -> void:
    _last_tick = tick
    _last_ack = last_input_seq
    _interp.push(tick, entities)
    for e in entities:
        _model(e.player_id)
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


func _on_shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int, headshot: bool) -> void:
    if hit >= 0:
        _last_hit_headshot[hit] = headshot
    if shooter == Net.player_id:
        # Our own tracer was drawn when we fired; only confirm hits. A
        # headshot gets a bigger, yellow marker.
        if hit >= 0:
            _hit_marker.add_theme_color_override("font_color", Color(1.0, 0.85, 0.2) if headshot else Color(1.0, 0.3, 0.3))
            _hit_marker.add_theme_font_size_override("font_size", 40 if headshot else 28)
            _hit_marker.modulate.a = 1.0
            create_tween().tween_property(_hit_marker, "modulate:a", 0.0, 0.25)
        return
    _spawn_tracer(origin, end, Color(1.0, 0.85, 0.4))


func _on_killed(killer: int, victim: int) -> void:
    var line := Label.new()
    line.text = "%s killed %s" % [_names.get(killer, "?"), _names.get(victim, "?")]
    if _last_hit_headshot.get(victim, false):
        line.text += " (headshot)"
    line.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
    if killer == Net.player_id or victim == Net.player_id:
        line.add_theme_color_override("font_color", Color(1.0, 0.9, 0.3))
    _kill_feed.add_child(line)
    get_tree().create_timer(KILL_FEED_SECONDS).timeout.connect(line.queue_free)
    if victim == Net.player_id:
        _death_label.text = "killed by %s\nrespawning..." % _names.get(killer, "?")
        _death_label.show()


func _on_disconnected() -> void:
    for c in _models.values():
        c.queue_free()
    _models.clear()
    _names.clear()
    _colours.clear()
    _interp.clear()
    _prediction.reset(Vector3.ZERO, true)
    _has_snapshot = false
    _scores.clear()
    if _map_node != null:
        _map_node.queue_free()
        _map_node = null
    Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
    _hud.hide()
    _menu.show()
    if _reject_reason != 0:
        _status.text = "rejected: %s" % P.reject_text(_reject_reason)
    elif not Net.error.is_empty():
        _status.text = Net.error
    else:
        _status.text = "disconnected"


func _local_tracer() -> void:
    # The newest predicted position is where the server will fire from.
    var eye := _prediction.state.pos + Vector3.UP * P.EYE_HEIGHT
    var dir := Movement.aim_dir(_yaw, _pitch)
    var dist: float = Net.map.raycast(eye, dir, P.WEAPON_RANGE)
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


func _on_map_loaded(map, mode: String) -> void:
    _prediction.map = map
    if _map_node != null:
        _map_node.queue_free()
    _map_node = Node3D.new()
    _map_node.name = "Map"
    add_child(_map_node)

    var b: Vector4 = map.bounds
    var plane := PlaneMesh.new()
    plane.size = Vector2(b.z - b.x, b.w - b.y)
    var floor_mesh := MeshInstance3D.new()
    floor_mesh.mesh = plane
    floor_mesh.position = Vector3((b.x + b.z) / 2, 0, (b.y + b.w) / 2)
    floor_mesh.material_override = _checker_material(Color(0.35, 0.37, 0.4), Color(0.5, 0.52, 0.55))
    _map_node.add_child(floor_mesh)

    var box_mat := _checker_material(Color(0.55, 0.45, 0.35), Color(0.65, 0.55, 0.42))
    for i in map.box_min.size():
        var size: Vector3 = map.box_max[i] - map.box_min[i]
        var mesh := BoxMesh.new()
        mesh.size = size
        var box := MeshInstance3D.new()
        box.mesh = mesh
        box.position = map.box_min[i] + size / 2
        box.material_override = box_mat
        _map_node.add_child(box)
    for i in map.obb_centre.size():
        var mesh := BoxMesh.new()
        mesh.size = map.obb_half[i] * 2
        var box := MeshInstance3D.new()
        box.mesh = mesh
        var axes: PackedVector3Array = map.obb_axes.slice(3 * i, 3 * i + 3)
        box.transform = Transform3D(Basis(axes[0], axes[1], axes[2]), map.obb_centre[i])
        box.material_override = box_mat
        _map_node.add_child(box)
    print("map %s (%s): %d boxes, %d of them rotated" % [map.name, mode, map.box_count(), map.obb_centre.size()])


func _on_spawned(id: int, _pos: Vector3, yaw: float) -> void:
    if id == Net.player_id:
        _yaw = yaw
        _pitch = 0.0


func _on_scoreboard(rows: Array) -> void:
    _scores = rows.duplicate()
    _scores.sort_custom(func(a, b): return a.score > b.score or (a.score == b.score and a.kills > b.kills))
    for child in _scoreboard_grid.get_children():
        child.queue_free()
    for header in ["player", "score", "kills", "deaths", "rating"]:
        _scoreboard_grid.add_child(_cell(header, true))
    for row in _scores:
        var me: bool = row.player_id == Net.player_id
        _scoreboard_grid.add_child(_cell(_names.get(row.player_id, "player %d" % row.player_id), me))
        _scoreboard_grid.add_child(_cell(str(row.score), me))
        _scoreboard_grid.add_child(_cell(str(row.kills), me))
        _scoreboard_grid.add_child(_cell(str(row.deaths), me))
        _scoreboard_grid.add_child(_cell(str(row.rating) if row.rating > 0 else "-", me))


func _on_match_state(phase: int, ends_at_tick: int, score_limit: int, winner: int) -> void:
    _phase = phase
    _phase_ends_at = ends_at_tick
    _score_limit = score_limit
    _winner = winner
    if phase == P.PHASE_INTERMISSION:
        _banner.text = "draw" if winner < 0 else "%s wins the round" % _names.get(winner, "?")
        _banner.show()
    else:
        _banner.hide()


func _update_match_hud() -> void:
    var seconds := maxi(_phase_ends_at - _last_tick, 0) / P.TICK_RATE
    var clock := "%d:%02d" % [seconds / 60, seconds % 60]
    var mine := 0
    var best := 0
    for row in _scores:
        if row.player_id == Net.player_id:
            mine = row.score
        best = maxi(best, row.score)
    if _phase == P.PHASE_INTERMISSION:
        _match_label.text = "next round in %s" % clock
    else:
        var limit := " / %d" % _score_limit if _score_limit > 0 else ""
        _match_label.text = "%s    you %d    best %d%s" % [clock, mine, best, limit]
    _scoreboard_panel.visible = _phase == P.PHASE_INTERMISSION or Input.is_action_pressed("scoreboard")


func _cell(text: String, highlight: bool) -> Label:
    var label := Label.new()
    label.text = text
    label.custom_minimum_size.x = 90
    if highlight:
        label.add_theme_color_override("font_color", Color(1.0, 0.9, 0.3))
    return label


## World-space triplanar checker with 1 m squares, so scale reads the same
## on the floor and on every box.
func _checker_material(dark: Color, light: Color) -> StandardMaterial3D:
    var img := Image.create(2, 2, false, Image.FORMAT_RGB8)
    img.fill(dark)
    img.set_pixel(0, 0, light)
    img.set_pixel(1, 1, light)
    var mat := StandardMaterial3D.new()
    mat.albedo_texture = ImageTexture.create_from_image(img)
    mat.texture_filter = BaseMaterial3D.TEXTURE_FILTER_NEAREST
    mat.uv1_triplanar = true
    mat.uv1_world_triplanar = true
    mat.uv1_scale = Vector3.ONE * 0.5
    return mat


func _flash_damage() -> void:
    _damage_flash.color.a = 0.35
    create_tween().tween_property(_damage_flash, "color:a", 0.0, 0.3)


## Returns the model for a player, creating it on first use: a box body and
## a ball head, matching the server's hitboxes. Your own model is hidden
## because the camera sits inside it.
func _model(id: int) -> Node3D:
    if _models.has(id):
        return _models[id]
    var root := Node3D.new()

    var body := MeshInstance3D.new()
    body.name = "Body"
    var box := BoxMesh.new()
    box.size = Vector3(P.BODY_HALF_WIDTH * 2, P.BODY_HEIGHT, P.BODY_HALF_DEPTH * 2)
    body.mesh = box
    body.position.y = P.BODY_HEIGHT / 2
    body.material_override = StandardMaterial3D.new()
    root.add_child(body)

    var head := MeshInstance3D.new()
    head.name = "Head"
    var ball := SphereMesh.new()
    ball.radius = P.HEAD_RADIUS
    ball.height = P.HEAD_RADIUS * 2
    head.mesh = ball
    head.position.y = P.PLAYER_HEIGHT - P.HEAD_RADIUS
    head.material_override = StandardMaterial3D.new()
    root.add_child(head)

    # A nose so you can see which way remote players face (-Z).
    var nose := MeshInstance3D.new()
    nose.name = "Nose"
    var nose_box := BoxMesh.new()
    nose_box.size = Vector3(0.08, 0.08, 0.12)
    nose.mesh = nose_box
    nose.position = Vector3(0, P.PLAYER_HEIGHT - P.HEAD_RADIUS, -P.HEAD_RADIUS)
    nose.material_override = StandardMaterial3D.new()
    root.add_child(nose)

    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = P.PLAYER_HEIGHT + 0.3
    label.text = _names.get(id, "player %d" % id)
    root.add_child(label)
    _paint(root, _colours.get(id, 0x808080))
    root.visible = false  # _process shows remote models once sampled
    add_child(root)
    _models[id] = root
    return root


func _setup_input_map() -> void:
    var keys := {
        "move_forward": KEY_W, "move_back": KEY_S, "move_left": KEY_A, "move_right": KEY_D, "jump": KEY_SPACE,
        "scoreboard": KEY_TAB,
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

    _match_label = Label.new()
    _match_label.set_anchors_preset(Control.PRESET_CENTER_TOP)
    _match_label.grow_horizontal = Control.GROW_DIRECTION_BOTH
    _match_label.position.y = 8
    _match_label.add_theme_font_size_override("font_size", 22)
    _hud.add_child(_match_label)

    _banner = _centered_label("")
    _banner.add_theme_font_size_override("font_size", 40)
    _banner.add_theme_color_override("font_color", Color(1.0, 0.9, 0.3))
    _banner.position.y -= 160
    _banner.hide()
    _hud.add_child(_banner)

    var board_center := CenterContainer.new()
    board_center.set_anchors_preset(Control.PRESET_FULL_RECT)
    board_center.mouse_filter = Control.MOUSE_FILTER_IGNORE
    _hud.add_child(board_center)
    _scoreboard_panel = PanelContainer.new()
    _scoreboard_panel.hide()
    board_center.add_child(_scoreboard_panel)
    _scoreboard_grid = GridContainer.new()
    _scoreboard_grid.columns = 5
    _scoreboard_panel.add_child(_scoreboard_grid)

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
    # Release builds stamp application/config/version (see `just release`).
    var version: String = ProjectSettings.get_setting("application/config/version", "")
    title.text = "lan-fps %s" % version if not version.is_empty() else "lan-fps"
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
        _colour_picker.color = _int_to_colour(int(cfg.get_value("player", "colour")))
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
            "--colour":
                if args[i + 1].is_valid_hex_number():
                    _colour_picker.color = _int_to_colour(args[i + 1].hex_to_int())
                    _colour_chosen = true
        i += 2
    if auto:
        _on_connect_pressed()
