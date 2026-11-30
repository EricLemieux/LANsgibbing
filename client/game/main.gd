extends Node3D
## Game client: a connect screen, then the server's map. Your own player is
## predicted locally and reconciled against snapshots. Remote players render
## DELAY_TICKS in the past, interpolated between snapshots. The server decides
## all hits; the local tracer is only a visual.
##
## Auto-connect from the command line (--colour is optional, RRGGBB hex):
##   godot --path client -- --connect 127.0.0.1:7777 --name ada --colour 3366cc
##
## Controls: WASD and mouse, space jumps, click fires, holding right click
## zooms, E picks up a weapon or gets into or out of a car (whichever is
## nearer), Q or the mouse wheel swaps weapons, Tab shows scores. In a car, W
## and S drive and reverse, A and D steer, and the mouse looks around it. On a
## gamepad: sticks, right trigger fires, left trigger zooms, A jumps, X
## interacts, Y swaps, Back shows scores; in a car the left stick steers, the
## right trigger drives and the left trigger reverses.

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")
const Prediction := preload("res://game/prediction.gd")
## Remembers the colour picked in the menu between runs.
const SETTINGS_PATH := "user://settings.cfg"
const Interpolation := preload("res://game/interpolation.gd")

const MOUSE_SENSITIVITY := 0.0025
## Radians per second with the right stick all the way over.
const STICK_LOOK_SPEED := 3.0
## Holding zoom on foot narrows the field of view to ZOOM_FOV degrees over
## ZOOM_SECONDS. Looking slows to match, so the view crosses the screen at
## the same speed, and your gun slides under the crosshair (see ADS_GRIP_Z).
const ZOOM_FOV := 30.0
const ZOOM_SECONDS := 0.12
const KILL_FEED_SECONDS := 4.0
## Held actions and the Input buttons they set.
const INPUT_BUTTONS := {"jump": P.BTN_JUMP, "fire": P.BTN_FIRE, "interact": P.BTN_INTERACT, "swap": P.BTN_SWAP}
## How each weapon looks: a box `size` across, up and along the barrel, its
## colour, and its tracer's colour and how long that lasts. Rockets draw
## themselves instead of a tracer. `recoil` is how hard it kicks, from 0 to
## 1 (see RECOIL_KICK).
const WEAPON_LOOKS := {
    P.WEAPON_PISTOL: {"size": Vector3(0.07, 0.14, 0.28), "colour": Color(0.25, 0.25, 0.28), "tracer": Color(1.0, 0.85, 0.4), "tracer_seconds": 0.12, "recoil": 0.6},
    P.WEAPON_RIFLE: {"size": Vector3(0.08, 0.14, 0.75), "colour": Color(0.3, 0.38, 0.22), "tracer": Color(1.0, 0.6, 0.25), "tracer_seconds": 0.12, "recoil": 0.4},
    P.WEAPON_SNIPER: {"size": Vector3(0.07, 0.12, 1.15), "colour": Color(0.2, 0.25, 0.42), "tracer": Color(0.55, 0.9, 1.0), "tracer_seconds": 0.5, "recoil": 1.0},
    P.WEAPON_ROCKET: {"size": Vector3(0.16, 0.16, 0.95), "colour": Color(0.4, 0.33, 0.2), "recoil": 0.9},
}
## At full recoil your gun jumps RECOIL_KICK metres back with its barrel
## tipped up RECOIL_RISE radians, and the view tips up RECOIL_PUNCH degrees.
## Only what's drawn moves, not where you aim. The fraction of the kick left
## after one second is exp(-RECOIL_RETURN).
const RECOIL_KICK := 0.12
const RECOIL_RISE := 0.35
const RECOIL_PUNCH := 1.5
const RECOIL_RETURN := 12.0
## Taking SHAKE_DAMAGE or more in one go shakes the view by up to
## SHAKE_DEGREES (pitch, yaw, roll) for SHAKE_SECONDS. Smaller hits shake
## less, for less time. The shake wobbles about SHAKE_SPEED times a second.
const SHAKE_DAMAGE := 40.0
const SHAKE_DEGREES := Vector3(3.0, 3.0, 5.0)
const SHAKE_SECONDS := 0.5
const SHAKE_SPEED := 18.0
## A gun's grip is this far from the back of its box.
const GRIP_BACK := 0.08
## Your own gun: where its grip sits relative to the camera, and its size.
const VIEWMODEL_GRIP := Vector3(0.2, -0.22, -0.45)
const VIEWMODEL_SCALE := 0.6
## Zoomed in, the gun slides below the middle of the view, this far in
## front of the camera, with the top of its box ADS_DROP metres below the
## crosshair: low enough to see past, close enough that its back runs off
## the bottom of the screen.
## Both are as they'd look unzoomed: the gun stays the same size on screen
## however far the view narrows. Recoil kicks it back ADS_KICK as far as at
## the hip, so it doesn't come through the camera.
const ADS_GRIP_Z := -0.17
const ADS_DROP := 0.05
const ADS_KICK := 0.3
## In a vehicle the camera follows it from CHASE_DISTANCE away, looking at a
## point CHASE_LOOK_HEIGHT above its centre, from CHASE_ELEVATION radians
## above level when the mouse hasn't tilted it.
const CHASE_DISTANCE := 7.0
const CHASE_LOOK_HEIGHT := 1.0
const CHASE_ELEVATION := 0.35
const TYRE_WIDTH := 0.3
## Space between a tyre's inner face and the side of the car's body.
const TYRE_GAP := 0.03
const BLOOD := Color(0.5, 0.0, 0.02)
const GIB := Color(0.65, 0.2, 0.22)
const EYE_WHITE := Color(0.92, 0.9, 0.85)
const PUPIL := Color(0.05, 0.05, 0.08)
const HEALTH_PACK_RED := Color(0.9, 0.05, 0.05)
## A health pack's plus is this deep. Its arms are as wide as the pack's box.
const HEALTH_PACK_DEPTH := 0.12
## The screen flashes these colours when we're hit and when we heal.
const HURT_FLASH := Color(0.8, 0.0, 0.0, 0.35)
const HEAL_FLASH := Color(0.1, 0.8, 0.25, 0.25)
## A rocket's blast next to a vehicle's: its fireball reaches about
## P.SPLASH_RADIUS.
const ROCKET_BLAST_SIZE := 0.6
const VEHICLE_BLAST_SIZE := 1.6
## A rocket starts trailing smoke this far out (m), clear of the shooter's
## view.
const ROCKET_TRAIL_START := 1.5

var _yaw := 0.0
var _pitch := 0.0
## The camera's field of view in degrees when not zoomed.
var _fov := 75.0
var _prediction := Prediction.new()
var _interp := Interpolation.new()
var _health := P.MAX_HEALTH
## The kick from our last shot, times the weapon's `recoil`, easing to 0.
var _recoil := 0.0
## How shaken the view is from 0 to 1, falling to 0 over SHAKE_SECONDS.
var _trauma := 0.0
var _shake_noise := FastNoiseLite.new()
## The red flash fading out, replaced by the next hit's.
var _flash_tween: Tween
var _names := {}  # player_id -> String
var _colours := {}  # player_id -> 0xRRGGBB, from the server
var _models := {}  # player_id -> Node3D
## The latest hit on each player, for the kill feed.
var _last_hit := {}  # player_id -> {headshot: bool, weapon: int}
## What each weapon spawner holds, from the server, and its node.
var _pickups: Array = []
var _pickup_nodes: Array[Node3D] = []
## Each health pack's plus, shown while the server says it's there.
var _health_nodes: Array[Node3D] = []
## Vehicle models by vehicle ID. They live under the map node, which takes
## them with it when the map changes.
var _vehicle_models := {}  # id -> Node3D
## Rockets in flight, also under the map node: their node, who fired them,
## the tick they left `origin` along `dir`, and where they blew up once the
## server says (null until then).
var _rockets := {}  # id -> {node, shooter, tick, origin, dir, end}
## Players from the newest snapshot, for who's in which vehicle.
var _latest_entities: Array = []
## The vehicle we were in at the last snapshot, or -1, to notice getting in.
var _riding := -1
## Whether the last input came from a gamepad, for the interact prompt.
var _using_pad := false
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
var _viewmodel: Node3D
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
var _vehicle_label: Label
var _crosshair: Label
var _weapon_label: Label
var _pickup_label: Label
var _screen_flash: ColorRect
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
    Net.pickups.connect(_on_pickups)
    Net.vehicle_destroyed.connect(_on_vehicle_destroyed)
    Net.rocket_fired.connect(_on_rocket_fired)
    Net.rocket_exploded.connect(_on_rocket_exploded)
    Net.disconnected.connect(_on_disconnected)
    _apply_cmdline()


func _input(event: InputEvent) -> void:
    if event is InputEventJoypadButton or (event is InputEventJoypadMotion and absf(event.axis_value) > 0.5):
        _using_pad = true
    elif event is InputEventKey or event is InputEventMouseButton:
        _using_pad = false


func _unhandled_input(event: InputEvent) -> void:
    if Net.state != Net.State.JOINED:
        return
    var captured := Input.mouse_mode == Input.MOUSE_MODE_CAPTURED
    if event is InputEventMouseMotion and captured:
        var turn: Vector2 = event.relative * MOUSE_SENSITIVITY * _look_scale()
        _yaw = wrapf(_yaw - turn.x, -PI, PI)
        _pitch = clampf(_pitch - turn.y, -P.MAX_PITCH, P.MAX_PITCH)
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
        if _prediction.state.vehicle >= 0:
            # The server reads these as steering and throttle while we drive.
            move = Vector2(Input.get_axis("steer_left", "steer_right"), Input.get_axis("reverse", "accelerate"))
        else:
            move = Input.get_vector("move_left", "move_right", "move_back", "move_forward")
        for action in INPUT_BUTTONS:
            # just_pressed catches a click or tap that ends between ticks,
            # and mouse wheel steps, which never stay pressed.
            if Input.is_action_pressed(action) or Input.is_action_just_pressed(action):
                buttons |= INPUT_BUTTONS[action]
    # The server rewinds other players to the tick we're drawing them at, so
    # shots land where they looked like they did.
    var seq := Net.send_input(move, _yaw, _pitch, buttons, _interp.render_tick)
    var fired := _prediction.apply(seq, move, _yaw, buttons)
    if fired != P.WEAPON_NONE:
        _recoil = WEAPON_LOOKS[fired].recoil
        if not P.WEAPONS[fired].rocket:
            _local_tracer(fired)


func _process(delta: float) -> void:
    if Net.state == Net.State.JOINED and Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        var look := Input.get_vector("look_left", "look_right", "look_up", "look_down")
        # Squared, so small stick movements aim finely.
        look *= look.length() * STICK_LOOK_SPEED * delta * _look_scale()
        _yaw = wrapf(_yaw - look.x, -PI, PI)
        _pitch = clampf(_pitch - look.y, -P.MAX_PITCH, P.MAX_PITCH)
    _interp.advance(delta)
    var mine := _prediction.state
    var riding := _interp.sample_vehicle(mine.vehicle) if mine.vehicle >= 0 else {}
    if riding.is_empty():
        _camera.position = _prediction.render_pos() + Vector3.UP * P.EYE_HEIGHT
        _camera.rotation = Vector3(_pitch, _yaw, 0.0)
    else:
        _chase(riding)
    _jolt_camera(delta)
    var armed := Net.state == Net.State.JOINED and mine.alive and riding.is_empty()
    var zoomed := armed and Input.mouse_mode == Input.MOUSE_MODE_CAPTURED and Input.is_action_pressed("zoom")
    _camera.fov = move_toward(_camera.fov, ZOOM_FOV if zoomed else _fov, (_fov - ZOOM_FOV) / ZOOM_SECONDS * delta)
    _show_gun(_viewmodel, mine.weapon() if armed else P.WEAPON_NONE)
    _aim_gun()
    _crosshair.visible = riding.is_empty()
    for node in _pickup_nodes:
        node.get_node("Gun").rotation.y += delta * 1.5
    for node in _health_nodes:
        node.rotation.y += delta * 1.5

    for id in _models:
        if id == Net.player_id:
            continue
        var c: Node3D = _models[id]
        var s := _interp.sample(id)
        # Players in vehicles are out of sight inside.
        c.visible = not s.is_empty() and s.vehicle < 0
        if not c.visible:
            continue
        c.position = s.pos
        c.rotation = Vector3(0.0, s.yaw, 0.0 if s.alive else PI / 2)
        _show_gun(c.get_node("Gun"), s.weapon)
    _update_vehicles()
    _update_rockets()

    if Net.state == Net.State.JOINED:
        _update_match_hud()
        _update_weapon_hud()
        _update_vehicle_hud(riding)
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


func _on_snapshot(tick: int, last_input_seq: int, entities: Array, vehicles: Array) -> void:
    _last_tick = tick
    _last_ack = last_input_seq
    _interp.push(tick, entities, vehicles)
    _latest_entities = entities
    for e in entities:
        _model(e.player_id)
        if e.player_id != Net.player_id:
            continue
        # Getting in, the camera starts out behind the vehicle.
        if e.vehicle >= 0 and _riding < 0:
            for v in vehicles:
                if v.id == e.vehicle:
                    var ahead: Vector3 = v.rot * Vector3.FORWARD
                    _yaw = atan2(-ahead.x, -ahead.z)
                    _pitch = 0.0
        _riding = e.vehicle
        if not _has_snapshot:
            _has_snapshot = true
            _prediction.reset(e)
        else:
            _prediction.reconcile(e, last_input_seq)
        if e.health < _health:
            _hurt(_health - e.health)
        elif e.health > _health and _health > 0:
            # A health pack. Respawning comes up from 0 and doesn't count.
            _flash(HEAL_FLASH)
        _health = e.health
        _health_label.text = "%d HP" % _health
        if e.alive:
            _death_label.hide()


func _on_shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int, headshot: bool, weapon: int, vehicle: int) -> void:
    if hit >= 0:
        _last_hit[hit] = {"headshot": headshot, "weapon": weapon}
        # Our own model isn't drawn, so neither is our blood.
        if hit != Net.player_id:
            _bleed(end, (end - origin).normalized())
    elif vehicle >= 0 or origin.distance_to(end) < P.WEAPON_RANGE - 0.01:
        # Short of full range with nobody hit means it stopped on a wall.
        _spark(end, (end - origin).normalized())
    # Our own tracer was drawn when we fired.
    if shooter == Net.player_id:
        return
    var look: Dictionary = WEAPON_LOOKS[weapon]
    _spawn_tracer(origin, end, look.tracer, look.tracer_seconds)


func _on_killed(killer: int, victim: int, cause: int) -> void:
    var line := Label.new()
    var killer_name: String = _names.get(killer, "?")
    var victim_name: String = _names.get(victim, "?")
    line.text = "%s killed %s" % [killer_name, victim_name]
    var last: Dictionary = _last_hit.get(victim, {})
    match cause:
        P.KILL_ROADKILL:
            line.text = "%s was roadkill" % victim_name if killer == victim else line.text + " (roadkill)"
        P.KILL_EXPLOSION:
            line.text = "%s blew up" % victim_name if killer == victim else line.text + " (explosion)"
        P.KILL_ROCKET:
            line.text = "%s blew themselves up" % victim_name if killer == victim else line.text + " (rocket)"
        _:
            if not last.is_empty():
                line.text += " (%s%s)" % [P.WEAPONS[last.weapon].name, ", headshot" if last.headshot else ""]
    line.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
    line.uppercase = true
    line.add_theme_font_size_override("font_size", 26)
    if killer == Net.player_id or victim == Net.player_id:
        line.add_theme_color_override("font_color", Color(1.0, 0.9, 0.3))
    _kill_feed.add_child(line)
    get_tree().create_timer(KILL_FEED_SECONDS).timeout.connect(line.queue_free)
    if victim == Net.player_id:
        _gib(_prediction.render_pos(), victim)
        var how := "killed by %s" % killer_name
        if cause == P.KILL_ROADKILL:
            how = "roadkill" if killer == victim else "run over by %s" % killer_name
        elif cause == P.KILL_EXPLOSION:
            how = "you blew up" if killer == victim else "blown up by %s" % killer_name
        elif cause == P.KILL_ROCKET:
            how = "your own rocket" if killer == victim else "killed by %s's rocket" % killer_name
        _death_label.text = "%s\nrespawning..." % how
        _death_label.show()
    else:
        # Where the victim is drawn, which is inside their vehicle if in one.
        var s := _interp.sample(victim)
        if not s.is_empty():
            _gib(s.pos, victim)


func _on_disconnected() -> void:
    for c in _models.values():
        c.queue_free()
    _models.clear()
    _names.clear()
    _colours.clear()
    _interp.clear()
    _prediction = Prediction.new()
    _has_snapshot = false
    _scores.clear()
    _pickups.clear()
    _pickup_nodes.clear()
    _health_nodes.clear()
    _vehicle_models.clear()
    _rockets.clear()
    _latest_entities.clear()
    _riding = -1
    _recoil = 0.0
    _trauma = 0.0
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


func _local_tracer(weapon: int) -> void:
    # The newest predicted position is where the server will fire from.
    var eye := _prediction.state.pos + Vector3.UP * P.EYE_HEIGHT
    var dir := Movement.aim_dir(_yaw, _pitch)
    var dist: float = Net.map.raycast(eye, dir, P.WEAPON_RANGE)
    var aim := Basis.from_euler(Vector3(_pitch, _yaw, 0.0))
    var look: Dictionary = WEAPON_LOOKS[weapon]
    # From the end of the viewmodel's barrel, so it isn't a dot.
    var muzzle := _viewmodel.transform * Vector3(0, 0, GRIP_BACK - look.size.z)
    _spawn_tracer(eye + aim * muzzle, eye + dir * dist, look.tracer.lightened(0.3), look.tracer_seconds)


func _spawn_tracer(from: Vector3, to: Vector3, color: Color, seconds: float) -> void:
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
    tween.tween_property(mat, "albedo_color:a", 0.0, seconds)
    tween.tween_callback(line.queue_free)


func _on_map_loaded(map, mode: String) -> void:
    _prediction.map = map
    _vehicle_models.clear()
    _rockets.clear()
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

    # Weapon spawners: a pad on the ground, with the weapon turning above it
    # once the server says what's there. On a map change the old list would
    # index the new map's spawners until then.
    _pickups = []
    _pickup_nodes.clear()
    var pad_mat := StandardMaterial3D.new()
    pad_mat.albedo_color = Color(0.2, 0.2, 0.22)
    for spawner in map.weapons:
        var node := Node3D.new()
        node.position = spawner.pos
        var pad := MeshInstance3D.new()
        var disc := CylinderMesh.new()
        disc.top_radius = 0.4
        disc.bottom_radius = 0.4
        disc.height = 0.04
        pad.mesh = disc
        pad.position.y = 0.02
        pad.material_override = pad_mat
        node.add_child(pad)
        var gun := _new_gun()
        gun.name = "Gun"
        gun.position.y = 0.8
        node.add_child(gun)
        var label := Label3D.new()
        label.name = "Label"
        label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
        label.position.y = 1.15
        label.font_size = 24
        # Up close it would fill the screen, and the pickup prompt names it.
        label.visibility_range_begin = 2.5
        label.visible = false
        node.add_child(label)
        _map_node.add_child(node)
        _pickup_nodes.append(node)

    # Health packs: a red plus turning where each one sits, shown once the
    # server says it's there.
    _health_nodes.clear()
    for pos in map.health_packs:
        var node := _new_health_pack()
        node.position = pos
        node.visible = false
        _map_node.add_child(node)
        _health_nodes.append(node)
    print("map %s (%s): %d boxes, %d of them rotated, %d weapon spawners, %d health packs, %d vehicles" % [
        map.name, mode, map.box_count(), map.obb_centre.size(), map.weapons.size(), map.health_packs.size(),
        map.vehicles.size()])


func _on_pickups(weapons: Array, health: Array) -> void:
    _pickups = weapons
    for i in mini(weapons.size(), _pickup_nodes.size()):
        var w: int = weapons[i]
        var node := _pickup_nodes[i]
        _show_gun(node.get_node("Gun"), w, true)
        var label: Label3D = node.get_node("Label")
        label.visible = w != P.WEAPON_NONE
        if label.visible:
            label.text = P.WEAPONS[w].name
    for i in mini(health.size(), _health_nodes.size()):
        _health_nodes[i].visible = health[i]


## What an interact press would do, the way the server decides
## (World::interact): {"exit": true} in a vehicle, else {"weapon": spawner}
## or {"vehicle": id} for whichever is nearer, or {} for nothing. Vehicles
## are where we draw them, which is close to where the server has them.
func _interact_target() -> Dictionary:
    var me := _prediction.state
    if not me.alive or Net.map == null:
        return {}
    if me.vehicle >= 0:
        return {"exit": true}
    var best := {}
    var best_distance := INF
    for i in _pickups.size():
        var w: int = _pickups[i]
        if w == P.WEAPON_NONE or me.weapons.has(w):
            continue
        var d: float = Net.map.weapons[i].pos.distance_to(me.pos)
        if d <= P.PICKUP_RADIUS and d < best_distance:
            best = {"weapon": i}
            best_distance = d
    var middle := me.pos + Vector3.UP * (P.PLAYER_HEIGHT / 2)
    for id in _interp.latest_vehicles():
        var v := _interp.sample_vehicle(id)
        if v.is_empty():
            continue
        var d := P.vehicle_distance(v.kind, v.pos, v.rot, middle)
        # The server picks the weapon on a tie.
        if d <= P.VEHICLE_REACH and d < best_distance:
            best = {"vehicle": id}
            best_distance = d
    return best


## Who's in a vehicle by the newest snapshot: player IDs in seat order, the
## driver first.
func _occupants(vehicle: int) -> Array[int]:
    var seats := {}
    for e in _latest_entities:
        if e.vehicle == vehicle:
            seats[e.seat] = e.player_id
    var keys := seats.keys()
    keys.sort()
    var ids: Array[int] = []
    for k in keys:
        ids.append(seats[k])
    return ids


## A health pack: a red plus of two bars, as wide as the pack's box and
## as high as its top, turning about the node's Y axis inside the box.
## tools/health_pack.gd shows the same plus in the editor.
func _new_health_pack() -> Node3D:
    var node := Node3D.new()
    var mat := StandardMaterial3D.new()
    mat.albedo_color = HEALTH_PACK_RED
    # Lit a little from inside, so it reads as red in the shade too.
    mat.emission_enabled = true
    mat.emission = HEALTH_PACK_RED
    mat.emission_energy_multiplier = 0.4
    var arm := P.HEALTH_PACK_HALF_WIDTH * 2
    for size in [Vector3(arm, arm / 3, HEALTH_PACK_DEPTH), Vector3(arm / 3, arm, HEALTH_PACK_DEPTH)]:
        var mesh := BoxMesh.new()
        mesh.size = size
        var bar := MeshInstance3D.new()
        bar.mesh = mesh
        bar.material_override = mat
        bar.position.y = P.HEALTH_PACK_HEIGHT - arm / 2
        node.add_child(bar)
    return node


## A gun: an empty node at the grip with a box running forward (-Z) from
## it. Hidden until _show_gun gives it a weapon.
func _new_gun() -> Node3D:
    var grip := Node3D.new()
    var mesh := MeshInstance3D.new()
    mesh.name = "Mesh"
    mesh.mesh = BoxMesh.new()
    mesh.material_override = StandardMaterial3D.new()
    mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
    grip.add_child(mesh)
    grip.set_meta("weapon", P.WEAPON_NONE)
    grip.visible = false
    return grip


## Shapes a gun from _new_gun as `weapon`, or hides it for P.WEAPON_NONE.
## `centred` turns it about its middle rather than the grip.
func _show_gun(grip: Node3D, weapon: int, centred := false) -> void:
    grip.visible = weapon != P.WEAPON_NONE
    if not grip.visible or grip.get_meta("weapon") == weapon:
        return
    grip.set_meta("weapon", weapon)
    var look: Dictionary = WEAPON_LOOKS[weapon]
    var mesh: MeshInstance3D = grip.get_node("Mesh")
    mesh.mesh.size = look.size
    mesh.position.z = 0.0 if centred else GRIP_BACK - look.size.z / 2
    mesh.material_override.albedo_color = look.colour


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


## Both weapon slots, the one in hand marked, with the wait before a
## semi-automatic weapon can fire again. And the interact prompt.
func _update_weapon_hud() -> void:
    var me := _prediction.state
    var lines := PackedStringArray()
    for i in 2:
        var w: int = me.weapons[i]
        var line: String = "-" if w == P.WEAPON_NONE else P.WEAPONS[w].name
        if w != P.WEAPON_NONE and me.cooldowns[i] > 0 and not P.WEAPONS[w].automatic:
            line += "  %.1f s" % (float(me.cooldowns[i]) / P.TICK_RATE)
        lines.append(("> " if i == me.active_slot else "  ") + line)
    _weapon_label.text = "\n".join(lines)

    var target := _interact_target()
    _pickup_label.visible = not target.is_empty()
    var key := "X" if _using_pad else "E"
    if target.has("exit"):
        _pickup_label.text = "[%s] get out" % key
    elif target.has("vehicle"):
        var kind: String = P.VEHICLES[_interp.latest_vehicles()[target.vehicle].kind].name
        var driven := not _occupants(target.vehicle).is_empty()
        _pickup_label.text = "[%s] %s the %s" % [key, "ride in" if driven else "drive", kind]
    elif target.has("weapon"):
        var weapon_name: String = P.WEAPONS[_pickups[target.weapon]].name
        if me.weapons.has(P.WEAPON_NONE):
            _pickup_label.text = "[%s] pick up %s" % [key, weapon_name]
        else:
            _pickup_label.text = "[%s] swap %s for %s" % [key, P.WEAPONS[me.weapon()].name, weapon_name]


## The vehicle we're in: its health, speed and our seat.
func _update_vehicle_hud(riding: Dictionary) -> void:
    _vehicle_label.visible = not riding.is_empty()
    if riding.is_empty():
        return
    var inside := _occupants(_prediction.state.vehicle)
    var seat := "driving" if not inside.is_empty() and inside[0] == Net.player_id else "passenger"
    _vehicle_label.text = "%s %d HP   %d km/h   %s" % [
        P.VEHICLES[riding.kind].name, riding.health, roundi(riding.vel.length() * 3.6), seat]


## Places your gun between the hip and the middle of the view, by how far
## the camera has zoomed, with the recoil on top.
func _aim_gun() -> void:
    var weapon: int = _viewmodel.get_meta("weapon")
    if weapon == P.WEAPON_NONE:
        return
    var zoom := clampf(inverse_lerp(_fov, ZOOM_FOV, _camera.fov), 0.0, 1.0) if _fov > ZOOM_FOV else 0.0
    var sights := Vector3(0.0, -WEAPON_LOOKS[weapon].size.y / 2 * VIEWMODEL_SCALE - ADS_DROP, ADS_GRIP_Z)
    var grip := VIEWMODEL_GRIP.lerp(sights, zoom) + Vector3.BACK * _recoil * RECOIL_KICK * lerpf(1.0, ADS_KICK, zoom)
    var hip := Transform3D(Basis(Vector3.RIGHT, _recoil * RECOIL_RISE).scaled_local(Vector3.ONE * VIEWMODEL_SCALE), grip)
    # Squeezing camera space across but not in depth undoes the zoom on
    # screen without moving the gun out into walls.
    var shrink := _look_scale()
    _viewmodel.transform = Transform3D(Basis.from_scale(Vector3(shrink, shrink, 1.0)), Vector3.ZERO) * hip


## Scales mouse and stick looking by how far the camera is zoomed in.
func _look_scale() -> float:
    return tan(deg_to_rad(_camera.fov) / 2) / tan(deg_to_rad(_fov) / 2)


## Places the camera behind and above a vehicle, turned by the mouse, and
## pulls it in front of any wall in the way.
func _chase(v: Dictionary) -> void:
    var target: Vector3 = v.pos + Vector3.UP * CHASE_LOOK_HEIGHT
    var up := clampf(CHASE_ELEVATION - _pitch, -0.2, 1.4)
    var back := Vector3(sin(_yaw) * cos(up), sin(up), cos(_yaw) * cos(up))
    var room: float = Net.map.raycast(target, back, CHASE_DISTANCE) if Net.map != null else CHASE_DISTANCE
    var at := target + back * maxf(room - 0.3, 1.0)
    at.y = maxf(at.y, 0.3)
    _camera.position = at
    _camera.look_at(target)


## Shows each vehicle in the newest snapshot where interpolation puts it, in
## its colour and with who's inside, and hides the rest.
func _update_vehicles() -> void:
    var present := _interp.latest_vehicles()
    for id in present:
        _vehicle_model(id, present[id].kind)
    for id in _vehicle_models:
        var model: Node3D = _vehicle_models[id]
        var v := _interp.sample_vehicle(id) if present.has(id) else {}
        model.visible = not v.is_empty()
        if v.is_empty():
            continue
        model.transform = Transform3D(Basis(v.rot), v.pos)
        if model.get_meta("colour") != v.colour:
            model.set_meta("colour", v.colour)
            model.get_meta("paint").albedo_color = _int_to_colour(v.colour)
        var names := PackedStringArray()
        for player in _occupants(id):
            names.append(_names.get(player, "?"))
        var label: Label3D = model.get_node("Label")
        label.text = ", ".join(names)
        label.visible = not names.is_empty() and id != _prediction.state.vehicle


## Returns the model for a vehicle, creating it on first use: its boxes
## from P.VEHICLES, matching what shots hit, with the body painted, the cabin
## glazed, and wheels and lights for show.
func _vehicle_model(id: int, kind: int) -> Node3D:
    if _vehicle_models.has(id):
        return _vehicle_models[id]
    var stats: Dictionary = P.VEHICLES[kind]
    var root := Node3D.new()
    var paint := StandardMaterial3D.new()
    var glass := StandardMaterial3D.new()
    glass.albedo_color = Color(0.12, 0.15, 0.2)
    glass.roughness = 0.15
    var rubber := StandardMaterial3D.new()
    rubber.albedo_color = Color(0.07, 0.07, 0.07)
    var body: Array = stats.boxes[0]
    var cabin: Array = stats.boxes[1]
    root.add_child(_box(body[0], body[1] * 2, paint))
    root.add_child(_box(cabin[0], cabin[1] * 2, glass))
    # A roof over the glass, in the paint.
    var roof := Vector3(cabin[1].x * 2 + 0.04, 0.08, cabin[1].z * 2 + 0.04)
    root.add_child(_box(cabin[0] + Vector3.UP * cabin[1].y, roof, paint))
    var lamp := StandardMaterial3D.new()
    lamp.albedo_color = Color(1.0, 0.95, 0.75)
    lamp.emission_enabled = true
    lamp.emission = Color(1.0, 0.9, 0.6)
    var tail := StandardMaterial3D.new()
    tail.albedo_color = Color(0.8, 0.05, 0.05)
    var front: float = body[0].z - body[1].z
    var back: float = body[0].z + body[1].z
    for side in [-1.0, 1.0]:
        var x: float = side * (body[1].x - 0.3)
        root.add_child(_box(Vector3(x, 0.1, front), Vector3(0.3, 0.14, 0.04), lamp))
        root.add_child(_box(Vector3(x, 0.1, back), Vector3(0.3, 0.12, 0.04), tail))
    for w in stats.wheels:
        var tyre := CylinderMesh.new()
        tyre.top_radius = stats.wheel_radius
        tyre.bottom_radius = stats.wheel_radius
        tyre.height = TYRE_WIDTH
        tyre.radial_segments = 10
        tyre.rings = 1
        var wheel := MeshInstance3D.new()
        wheel.mesh = tyre
        wheel.material_override = rubber
        # Just outside the body's side, so the two don't cut through each other.
        wheel.position = Vector3(signf(w.x) * (body[1].x + TYRE_GAP + TYRE_WIDTH / 2), w.y, w.z)
        wheel.rotation.z = PI / 2
        root.add_child(wheel)
    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = cabin[0].y + cabin[1].y + 0.5
    root.add_child(label)
    root.set_meta("paint", paint)
    root.set_meta("colour", -1)
    root.visible = false
    _map_node.add_child(root)
    _vehicle_models[id] = root
    return root


func _box(centre: Vector3, size: Vector3, material: Material) -> MeshInstance3D:
    var mesh := BoxMesh.new()
    mesh.size = size
    var box := MeshInstance3D.new()
    box.mesh = mesh
    box.position = centre
    box.material_override = material
    return box


func _on_vehicle_destroyed(id: int, pos: Vector3) -> void:
    if _vehicle_models.has(id):
        _vehicle_models[id].hide()
    _explode(pos, VEHICLE_BLAST_SIZE)


## A fireball, smoke and flying bits, lit by a flash. `size` 1 is a
## vehicle's; smaller ones throw fewer things less far. From size 1 up the
## puffs grow too and a column of smoke hangs over it.
func _explode(at: Vector3, size := 1.0) -> void:
    var node := Node3D.new()
    node.position = at
    add_child(node)

    var puff := SphereMesh.new()
    puff.radius = 0.4
    puff.height = 0.8
    puff.radial_segments = 8
    puff.rings = 4
    var puff_mat := StandardMaterial3D.new()
    puff_mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    puff_mat.vertex_color_use_as_albedo = true
    puff_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    puff.material = puff_mat
    var fire := CPUParticles3D.new()
    fire.mesh = puff
    fire.amount = int(64 * size)
    fire.lifetime = 1.2
    fire.one_shot = true
    fire.explosiveness = 1.0
    fire.direction = Vector3.UP
    fire.spread = 180.0
    fire.initial_velocity_min = 3.0 * size
    fire.initial_velocity_max = 9.0 * size
    fire.damping_min = 4.0
    fire.damping_max = 6.0
    # Hot gas rises.
    fire.gravity = Vector3(0, 2.0, 0)
    fire.scale_amount_min = 0.6 * maxf(size, 1.0)
    fire.scale_amount_max = 1.8 * maxf(size, 1.0)
    var ramp := Gradient.new()
    ramp.set_color(0, Color(1.0, 0.95, 0.6))
    ramp.set_color(1, Color(0.12, 0.12, 0.12, 0.0))
    ramp.add_point(0.2, Color(1.0, 0.55, 0.1))
    ramp.add_point(0.5, Color(0.35, 0.33, 0.32, 0.8))
    fire.color_ramp = ramp
    node.add_child(fire)

    var bit := BoxMesh.new()
    bit.size = Vector3.ONE * 0.18
    var bit_mat := StandardMaterial3D.new()
    bit_mat.albedo_color = Color(0.15, 0.15, 0.15)
    bit.material = bit_mat
    var debris := CPUParticles3D.new()
    debris.mesh = bit
    debris.amount = int(20 * size)
    debris.lifetime = 1.6
    debris.one_shot = true
    debris.explosiveness = 1.0
    debris.direction = Vector3.UP
    debris.spread = 70.0
    debris.initial_velocity_min = 6.0 * size
    debris.initial_velocity_max = 13.0 * size
    debris.gravity = Vector3(0, -P.GRAVITY, 0)
    debris.angular_velocity_min = -720.0
    debris.angular_velocity_max = 720.0
    node.add_child(debris)

    var flash := OmniLight3D.new()
    flash.light_color = Color(1.0, 0.6, 0.25)
    flash.light_energy = 8.0 * size
    flash.omni_range = 14.0 * size
    flash.position.y = 1.0 * size
    node.add_child(flash)
    create_tween().tween_property(flash, "light_energy", 0.0, 0.6 * maxf(size, 1.0))

    fire.emitting = true
    debris.emitting = true
    var seconds := 2.5
    if size >= 1.0:
        var smoke := _smoke_column(size)
        node.add_child(smoke)
        smoke.emitting = true
        seconds = smoke.lifetime * 2.0
    get_tree().create_timer(seconds).timeout.connect(node.queue_free)


## Dark smoke that keeps rising from a big explosion for a few seconds,
## spreading out and thinning as it goes.
func _smoke_column(size: float) -> CPUParticles3D:
    var puff := SphereMesh.new()
    puff.radius = 0.5
    puff.height = 1.0
    puff.radial_segments = 8
    puff.rings = 4
    var mat := StandardMaterial3D.new()
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    mat.vertex_color_use_as_albedo = true
    mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    puff.material = mat
    var smoke := CPUParticles3D.new()
    smoke.mesh = puff
    smoke.amount = int(30 * size)
    smoke.lifetime = 3.0
    smoke.one_shot = true
    # Half of it comes at once, the rest trickles out after.
    smoke.explosiveness = 0.5
    smoke.emission_shape = CPUParticles3D.EMISSION_SHAPE_SPHERE
    smoke.emission_sphere_radius = 0.8 * size
    smoke.direction = Vector3.UP
    smoke.spread = 20.0
    smoke.initial_velocity_min = 1.5
    smoke.initial_velocity_max = 3.0
    smoke.gravity = Vector3(0, 0.5, 0)
    var grow := Curve.new()
    grow.max_value = 4.0
    grow.add_point(Vector2(0.0, 1.0))
    grow.add_point(Vector2(1.0, 4.0))
    smoke.scale_amount_curve = grow
    var ramp := Gradient.new()
    ramp.set_color(0, Color(0.1, 0.1, 0.1, 0.0))
    ramp.set_color(1, Color(0.3, 0.3, 0.3, 0.0))
    ramp.add_point(0.1, Color(0.12, 0.12, 0.12, 0.85))
    ramp.add_point(0.6, Color(0.22, 0.22, 0.22, 0.5))
    smoke.color_ramp = ramp
    return smoke


func _on_rocket_fired(id: int, shooter: int, tick: int, origin: Vector3, dir: Vector3) -> void:
    if _map_node == null:
        return
    # A shell pointing where it flies, with a flame at the back.
    var node := Node3D.new()
    node.basis = Basis.looking_at(dir, Vector3.UP if absf(dir.y) < 0.99 else Vector3.BACK)
    node.position = origin
    node.visible = false
    var shell := StandardMaterial3D.new()
    shell.albedo_color = Color(0.3, 0.32, 0.28)
    node.add_child(_box(Vector3.ZERO, Vector3(0.1, 0.1, 0.4), shell))
    var flame := StandardMaterial3D.new()
    flame.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    flame.albedo_color = Color(1.0, 0.75, 0.35)
    node.add_child(_box(Vector3(0, 0, 0.24), Vector3(0.07, 0.07, 0.08), flame))
    var glow := OmniLight3D.new()
    glow.light_color = Color(1.0, 0.6, 0.25)
    glow.light_energy = 1.5
    glow.omni_range = 3.0
    glow.position.z = 0.3
    node.add_child(glow)
    node.add_child(_rocket_trail())
    _map_node.add_child(node)
    _rockets[id] = {"node": node, "shooter": shooter, "tick": tick, "origin": origin, "dir": dir, "end": null}


func _on_rocket_exploded(id: int, pos: Vector3, _hit: bool) -> void:
    if not _rockets.has(id):
        _explode(pos, ROCKET_BLAST_SIZE)
        return
    # It goes off once it's drawn getting there; see _update_rockets.
    _rockets[id].end = pos


## Puts each rocket where it is at the tick other players are drawn at.
## Ours are drawn that far ahead, at about the tick we're predicted at, so
## they leave from where we stand. A rocket the server says blew up goes off
## when it's drawn reaching that point.
func _update_rockets() -> void:
    for id in _rockets.keys():
        var r: Dictionary = _rockets[id]
        var now := _interp.render_tick
        if r.shooter == Net.player_id:
            now += Interpolation.DELAY_TICKS
        var flown := maxf(now - r.tick, 0.0) * P.ROCKET_SPEED / P.TICK_RATE
        if r.end != null and flown >= r.origin.distance_to(r.end):
            _end_rocket(id)
            continue
        var node: Node3D = r.node
        var to: Vector3 = r.origin + r.dir * flown
        # Smoke comes from the whole stretch flown since the last frame, but
        # none of it nearer the shooter than ROCKET_TRAIL_START.
        var moved := minf(node.position.distance_to(to), maxf(flown - ROCKET_TRAIL_START, 0.0))
        var trail: CPUParticles3D = node.get_node("Trail")
        trail.position.z = 0.2 + moved / 2
        trail.emission_box_extents.z = maxf(moved / 2, 0.05)
        node.position = to
        node.visible = now >= r.tick
        var smoking := node.visible and flown > ROCKET_TRAIL_START
        if trail.emitting != smoking:
            trail.emitting = smoking


## Blows up a rocket where the server said it did. Its smoke trail stays
## behind and fades.
func _end_rocket(id: int) -> void:
    var r: Dictionary = _rockets[id]
    _rockets.erase(id)
    var trail: CPUParticles3D = r.node.get_node("Trail")
    trail.emitting = false
    trail.reparent(self)
    get_tree().create_timer(trail.lifetime).timeout.connect(trail.queue_free)
    r.node.queue_free()
    _explode(r.end, ROCKET_BLAST_SIZE)


## Smoke puffs that hang where a rocket has been, growing and fading. They
## come from a strip behind it as long as it flew since the last frame (see
## _update_rockets), so the trail has no gaps at any frame rate.
func _rocket_trail() -> CPUParticles3D:
    var puff := SphereMesh.new()
    puff.radius = 0.08
    puff.height = 0.16
    puff.radial_segments = 8
    puff.rings = 4
    var mat := StandardMaterial3D.new()
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    mat.vertex_color_use_as_albedo = true
    mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    puff.material = mat
    var trail := CPUParticles3D.new()
    trail.name = "Trail"
    trail.mesh = puff
    trail.emitting = false
    trail.amount = 90
    trail.lifetime = 0.7
    trail.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
    trail.emission_box_extents = Vector3(0.03, 0.03, 0.05)
    trail.spread = 180.0
    trail.initial_velocity_min = 0.1
    trail.initial_velocity_max = 0.4
    trail.gravity = Vector3(0, 0.5, 0)
    var grow := Curve.new()
    grow.max_value = 2.5
    grow.add_point(Vector2(0.0, 1.0))
    grow.add_point(Vector2(1.0, 2.5))
    trail.scale_amount_curve = grow
    var ramp := Gradient.new()
    ramp.set_color(0, Color(0.9, 0.85, 0.8, 0.7))
    ramp.set_color(1, Color(0.6, 0.6, 0.6, 0.0))
    trail.color_ramp = ramp
    return trail


## Blood from a hit at `at`, most of it carried on `along` the shot and a
## little splashing back toward the shooter.
func _bleed(at: Vector3, along: Vector3) -> void:
    _play(at, 1.0, [
        _chunks(BLOOD, 14, 0.06, along, 30.0, Vector2(1.5, 4.5), 0.5),
        _chunks(BLOOD, 6, 0.05, -along, 45.0, Vector2(1.0, 2.5), 0.4),
    ])


## Sparks off a wall (or vehicle) a shot stopped at `at`, flying `along`
## the shot, bouncing back toward the shooter.
func _spark(at: Vector3, along: Vector3) -> void:
    var sparks := _chunks(Color.WHITE, 10, 0.02, -along, 70.0, Vector2(2.0, 6.0), 0.3)
    # Thin streaks that point the way they fly.
    var streak: BoxMesh = sparks.mesh
    streak.size = Vector3(0.015, 0.09, 0.015)
    sparks.particle_flag_align_y = true
    var mat: StandardMaterial3D = streak.material
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    mat.vertex_color_use_as_albedo = true
    var ramp := Gradient.new()
    ramp.set_color(0, Color(1.0, 0.95, 0.7))
    ramp.set_color(1, Color(1.0, 0.4, 0.05))
    sparks.color_ramp = ramp
    # Out of the wall, so they don't start inside it.
    _play(at - along * 0.03, 0.4, [sparks])


## Gibs for a player killed standing at `pos`: sprays and a mist of blood,
## chunks thrown up from their whole body, some in their colour, and their
## eyes out of their head.
func _gib(pos: Vector3, id: int) -> void:
    var spray := _chunks(BLOOD, 96, 0.07, Vector3.UP, 180.0, Vector2(2.0, 6.0), 0.9)
    var gush := _chunks(BLOOD, 30, 0.11, Vector3.UP, 50.0, Vector2(4.0, 9.0), 1.1)
    var meat := _chunks(GIB, 12, 0.16, Vector3.UP, 60.0, Vector2(3.0, 7.0), 1.0)
    var cloth := _chunks(_int_to_colour(_colours.get(id, 0x808080)), 8, 0.14, Vector3.UP, 60.0, Vector2(3.0, 7.0), 1.0)
    for p in [gush, meat, cloth]:
        p.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
        p.emission_box_extents = Vector3(P.BODY_HALF_WIDTH, P.BODY_HEIGHT / 2, P.BODY_HALF_DEPTH)
    var eyes := _eyes()
    eyes.position.y = P.PLAYER_HEIGHT - P.HEAD_RADIUS - P.BODY_HEIGHT / 2
    _play(pos + Vector3.UP * P.BODY_HEIGHT / 2, 2.0, [spray, gush, _blood_mist(), meat, cloth, eyes])


## A red cloud that bursts out of a gibbed body and hangs for a moment.
func _blood_mist() -> CPUParticles3D:
    var puff := SphereMesh.new()
    puff.radius = 0.25
    puff.height = 0.5
    puff.radial_segments = 8
    puff.rings = 4
    var mat := StandardMaterial3D.new()
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    mat.vertex_color_use_as_albedo = true
    mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    puff.material = mat
    var mist := CPUParticles3D.new()
    mist.mesh = puff
    mist.amount = 12
    mist.lifetime = 0.9
    mist.one_shot = true
    mist.explosiveness = 1.0
    mist.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
    mist.emission_box_extents = Vector3(P.BODY_HALF_WIDTH, P.BODY_HEIGHT / 2, P.BODY_HALF_DEPTH)
    mist.spread = 180.0
    mist.initial_velocity_min = 1.0
    mist.initial_velocity_max = 3.0
    mist.damping_min = 3.0
    mist.damping_max = 5.0
    mist.gravity = Vector3(0, -1.0, 0)
    var grow := Curve.new()
    grow.max_value = 2.5
    grow.add_point(Vector2(0.0, 1.0))
    grow.add_point(Vector2(1.0, 2.5))
    mist.scale_amount_curve = grow
    var ramp := Gradient.new()
    # Unshaded, so darker than BLOOD to look the same.
    ramp.set_color(0, Color(BLOOD.darkened(0.3), 0.5))
    ramp.set_color(1, Color(BLOOD.darkened(0.5), 0.0))
    mist.color_ramp = ramp
    return mist


## A pair of eyeballs, pupils and all, popping out of a gibbed head and
## tumbling away.
func _eyes() -> CPUParticles3D:
    var white := SphereMesh.new()
    white.radius = 0.07
    white.height = 0.14
    white.radial_segments = 12
    white.rings = 6
    var pupil := SphereMesh.new()
    pupil.radius = 0.035
    pupil.height = 0.07
    pupil.radial_segments = 8
    pupil.rings = 4
    var pupil_arrays := pupil.get_mesh_arrays()
    var verts: PackedVector3Array = pupil_arrays[Mesh.ARRAY_VERTEX]
    for i in verts.size():
        verts[i].z -= 0.045
    pupil_arrays[Mesh.ARRAY_VERTEX] = verts
    var mesh := ArrayMesh.new()
    mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, white.get_mesh_arrays())
    mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, pupil_arrays)
    var white_mat := StandardMaterial3D.new()
    white_mat.albedo_color = EYE_WHITE
    white_mat.roughness = 0.3
    mesh.surface_set_material(0, white_mat)
    var pupil_mat := StandardMaterial3D.new()
    pupil_mat.albedo_color = PUPIL
    mesh.surface_set_material(1, pupil_mat)
    var eyes := _chunks(EYE_WHITE, 2, 0.14, Vector3.UP, 30.0, Vector2(3.0, 6.0), 1.8)
    eyes.mesh = mesh
    eyes.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
    eyes.emission_box_extents = Vector3(0.08, 0.02, 0.02)
    eyes.scale_amount_min = 1.0
    eyes.scale_amount_max = 1.0
    eyes.angular_velocity_min = -540.0
    eyes.angular_velocity_max = 540.0
    return eyes


## A one-shot burst of `amount` cubes `size` across, thrown along
## `direction` within `spread` degrees at `speed` m/s (min, max), falling
## and then shrinking away by the end of `lifetime` seconds.
func _chunks(colour: Color, amount: int, size: float, direction: Vector3, spread: float, speed: Vector2, lifetime: float) -> CPUParticles3D:
    var cube := BoxMesh.new()
    cube.size = Vector3.ONE * size
    var mat := StandardMaterial3D.new()
    mat.albedo_color = colour
    cube.material = mat
    var p := CPUParticles3D.new()
    p.mesh = cube
    p.amount = amount
    p.lifetime = lifetime
    p.one_shot = true
    p.explosiveness = 1.0
    p.direction = direction
    p.spread = spread
    p.initial_velocity_min = speed.x
    p.initial_velocity_max = speed.y
    p.gravity = Vector3(0, -P.GRAVITY, 0)
    p.scale_amount_min = 0.5
    p.scale_amount_max = 1.5
    var shrink := Curve.new()
    shrink.add_point(Vector2(0.0, 1.0))
    shrink.add_point(Vector2(0.6, 1.0))
    shrink.add_point(Vector2(1.0, 0.0))
    p.scale_amount_curve = shrink
    return p


## Starts one-shot `emitters` at `at` and frees them after `seconds`.
func _play(at: Vector3, seconds: float, emitters: Array) -> void:
    var node := Node3D.new()
    node.position = at
    add_child(node)
    for e in emitters:
        node.add_child(e)
        e.emitting = true
    get_tree().create_timer(seconds).timeout.connect(node.queue_free)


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


## Flashes the screen red and shakes the view, harder for a bigger hit.
func _hurt(damage: int) -> void:
    _flash(HURT_FLASH)
    _trauma = minf(_trauma + damage / SHAKE_DAMAGE, 1.0)


## Tints the screen `colour` and fades it out.
func _flash(colour: Color) -> void:
    # A rifle hits again before the last flash has faded, and that fade
    # would keep setting the alpha over this one.
    if _flash_tween != null:
        _flash_tween.kill()
    _screen_flash.color = colour
    _flash_tween = create_tween()
    _flash_tween.tween_property(_screen_flash, "color:a", 0.0, 0.3)


## Tips the view up by the recoil and shakes it by the trauma, on top of
## where _process pointed it this frame, and eases both off. Turning the
## camera this way leaves _yaw and _pitch, our aim, alone.
func _jolt_camera(delta: float) -> void:
    _recoil *= exp(-RECOIL_RETURN * delta)
    _trauma = move_toward(_trauma, 0.0, delta / SHAKE_SECONDS)
    var shake := SHAKE_DEGREES * _trauma
    var t := Time.get_ticks_msec() / 1000.0 * SHAKE_SPEED
    # Each axis reads its own row of the noise, so they wobble separately.
    _camera.rotate_object_local(Vector3.UP, deg_to_rad(shake.y * _shake_noise.get_noise_2d(t, 10.0)))
    _camera.rotate_object_local(Vector3.RIGHT, deg_to_rad(shake.x * _shake_noise.get_noise_2d(t, 0.0) + _recoil * RECOIL_PUNCH))
    _camera.rotate_object_local(Vector3.BACK, deg_to_rad(shake.z * _shake_noise.get_noise_2d(t, 20.0)))


## Returns the model for a player, creating it on first use: a box body and
## a ball head, matching the server's hitboxes, with eyes and a gun that
## are only drawn. Your own model is hidden because the camera sits
## inside it.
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

    # White eyes so you can see which way remote players face (-Z). Drawn
    # only, never hit.
    var eye_ball := SphereMesh.new()
    eye_ball.radius = 0.05
    eye_ball.height = 0.1
    var eye_white := StandardMaterial3D.new()
    eye_white.albedo_color = Color.WHITE
    for x in [-0.085, 0.085]:
        var eye := MeshInstance3D.new()
        eye.mesh = eye_ball
        eye.material_override = eye_white
        eye.position = head.position + Vector3(x, 0.08, -0.155)
        root.add_child(eye)

    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = P.PLAYER_HEIGHT + 0.3
    label.text = _names.get(id, "player %d" % id)
    root.add_child(label)

    # In the right hand, pointing where they face.
    var gun := _new_gun()
    gun.name = "Gun"
    gun.position = Vector3(P.BODY_HALF_WIDTH + 0.05, 1.15, -P.BODY_HALF_DEPTH)
    root.add_child(gun)
    _paint(root, _colours.get(id, 0x808080))
    root.visible = false  # _process shows remote models once sampled
    add_child(root)
    _models[id] = root
    return root


## Binds keyboard, mouse and gamepad, leaving alone any action the project
## settings define.
func _setup_input_map() -> void:
    var bindings := {
        "move_forward": [_key(KEY_W), _stick(JOY_AXIS_LEFT_Y, -1.0)],
        "move_back": [_key(KEY_S), _stick(JOY_AXIS_LEFT_Y, 1.0)],
        "move_left": [_key(KEY_A), _stick(JOY_AXIS_LEFT_X, -1.0)],
        "move_right": [_key(KEY_D), _stick(JOY_AXIS_LEFT_X, 1.0)],
        "look_left": [_stick(JOY_AXIS_RIGHT_X, -1.0)],
        "look_right": [_stick(JOY_AXIS_RIGHT_X, 1.0)],
        "look_up": [_stick(JOY_AXIS_RIGHT_Y, -1.0)],
        "look_down": [_stick(JOY_AXIS_RIGHT_Y, 1.0)],
        "jump": [_key(KEY_SPACE), _pad(JOY_BUTTON_A)],
        "fire": [_mouse(MOUSE_BUTTON_LEFT), _stick(JOY_AXIS_TRIGGER_RIGHT, 1.0)],
        "zoom": [_mouse(MOUSE_BUTTON_RIGHT), _stick(JOY_AXIS_TRIGGER_LEFT, 1.0)],
        "interact": [_key(KEY_E), _pad(JOY_BUTTON_X)],
        "accelerate": [_key(KEY_W), _stick(JOY_AXIS_TRIGGER_RIGHT, 1.0)],
        "reverse": [_key(KEY_S), _stick(JOY_AXIS_TRIGGER_LEFT, 1.0)],
        "steer_left": [_key(KEY_A), _stick(JOY_AXIS_LEFT_X, -1.0)],
        "steer_right": [_key(KEY_D), _stick(JOY_AXIS_LEFT_X, 1.0)],
        "swap": [_key(KEY_Q), _mouse(MOUSE_BUTTON_WHEEL_UP), _mouse(MOUSE_BUTTON_WHEEL_DOWN), _pad(JOY_BUTTON_Y)],
        "scoreboard": [_key(KEY_TAB), _pad(JOY_BUTTON_BACK)],
    }
    for action in bindings:
        if InputMap.has_action(action):
            continue
        # Fire and zoom need a trigger past half way; sticks have a small
        # dead zone.
        InputMap.add_action(action, 0.5 if action in ["fire", "zoom"] else 0.2)
        for ev in bindings[action]:
            InputMap.action_add_event(action, ev)


static func _key(code: Key) -> InputEvent:
    var ev := InputEventKey.new()
    ev.physical_keycode = code
    return ev


static func _mouse(button: MouseButton) -> InputEvent:
    var ev := InputEventMouseButton.new()
    ev.button_index = button
    return ev


static func _pad(button: JoyButton) -> InputEvent:
    var ev := InputEventJoypadButton.new()
    ev.button_index = button
    return ev


static func _stick(axis: JoyAxis, direction: float) -> InputEvent:
    var ev := InputEventJoypadMotion.new()
    ev.axis = axis
    ev.axis_value = direction
    return ev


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
    _camera.fov = _fov
    add_child(_camera)
    # One wobble per unit, so SHAKE_SPEED sets how fast the view shakes.
    _shake_noise.frequency = 1.0
    _viewmodel = _new_gun()
    _viewmodel.position = VIEWMODEL_GRIP
    _viewmodel.scale = Vector3.ONE * VIEWMODEL_SCALE
    _camera.add_child(_viewmodel)


func _build_ui() -> void:
    var layer := CanvasLayer.new()
    add_child(layer)

    _hud = Control.new()
    _hud.set_anchors_preset(Control.PRESET_FULL_RECT)
    _hud.mouse_filter = Control.MOUSE_FILTER_IGNORE
    _hud.hide()
    layer.add_child(_hud)

    _screen_flash = ColorRect.new()
    _screen_flash.set_anchors_preset(Control.PRESET_FULL_RECT)
    _screen_flash.color = Color(HURT_FLASH, 0.0)
    _screen_flash.mouse_filter = Control.MOUSE_FILTER_IGNORE
    _hud.add_child(_screen_flash)

    _hud_stats = Label.new()
    _hud_stats.position = Vector2(8, 8)
    _hud.add_child(_hud_stats)

    _crosshair = _centered_label("+")
    _hud.add_child(_crosshair)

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

    _vehicle_label = Label.new()
    _vehicle_label.set_anchors_preset(Control.PRESET_BOTTOM_LEFT)
    _vehicle_label.position += Vector2(16, -84)
    _vehicle_label.add_theme_font_size_override("font_size", 22)
    _vehicle_label.hide()
    _hud.add_child(_vehicle_label)

    _weapon_label = Label.new()
    _weapon_label.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
    _weapon_label.grow_horizontal = Control.GROW_DIRECTION_BEGIN
    _weapon_label.grow_vertical = Control.GROW_DIRECTION_BEGIN
    _weapon_label.position += Vector2(-16, -16)
    _weapon_label.add_theme_font_size_override("font_size", 22)
    _hud.add_child(_weapon_label)

    _pickup_label = _centered_label("")
    _pickup_label.add_theme_font_size_override("font_size", 20)
    _pickup_label.position.y += 60
    _pickup_label.hide()
    _hud.add_child(_pickup_label)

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
