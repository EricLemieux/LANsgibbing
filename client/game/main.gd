extends Node3D
## Game client: a connect screen, then the server's map. Your own player is
## predicted locally and reconciled against snapshots. Remote players render
## DELAY_TICKS in the past, interpolated between snapshots. The server decides
## all hits; the local tracer is only a visual.
##
## Auto-connect from the command line (--colour is optional, RRGGBB hex):
##   godot --path client -- --connect 127.0.0.1:7777 --name ada --colour 3366cc
##
## The controls are listed in game/controls.gd.

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")
const Prediction := preload("res://game/prediction.gd")
## Remembers the colour picked in the menu between runs.
const SETTINGS_PATH := "user://settings.cfg"
const Interpolation := preload("res://game/interpolation.gd")
const Controls := preload("res://game/controls.gd")
const Effects := preload("res://game/effects.gd")
const Models := preload("res://game/models.gd")
const Rockets := preload("res://game/rockets.gd")
const Hud := preload("res://game/hud.gd")

const MOUSE_SENSITIVITY := 0.0025
## Radians per second with the right stick all the way over.
const STICK_LOOK_SPEED := 3.0
## Holding zoom on foot narrows the field of view to ZOOM_FOV degrees over
## ZOOM_SECONDS. Looking slows to match, so the view crosses the screen at
## the same speed, and your gun slides under the crosshair (see ADS_GRIP_Z).
const ZOOM_FOV := 30.0
const ZOOM_SECONDS := 0.12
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
var _names := {}  # player_id -> String
var _colours := {}  # player_id -> 0xRRGGBB, from the server
var _models := {}  # player_id -> Node3D
## What each weapon spawner holds, from the server, and its node.
var _pickups: Array = []
var _pickup_nodes: Array[Node3D] = []
## Each health pack's plus, shown while the server says it's there.
var _health_nodes: Array[Node3D] = []
## Vehicle models by vehicle ID. They live under the map node, which takes
## them with it when the map changes.
var _vehicle_models := {}  # id -> Node3D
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

var _camera: Camera3D
var _effects: Effects
var _rockets: Rockets
var _hud: Hud
var _viewmodel: Node3D
var _menu: Control
var _address: LineEdit
var _name: LineEdit
var _colour_picker: ColorPickerButton
## False until a colour is picked, loaded from settings, or given on the
## command line. Until then the server chooses (saved colour or default).
var _colour_chosen := false
var _status: Label


func _ready() -> void:
    Controls.setup()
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
    Net.pickups.connect(_on_pickups)
    Net.vehicle_destroyed.connect(_on_vehicle_destroyed)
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
        for action in Controls.BUTTONS:
            # just_pressed catches a click or tap that ends between ticks,
            # and mouse wheel steps, which never stay pressed.
            if Input.is_action_pressed(action) or Input.is_action_just_pressed(action):
                buttons |= Controls.BUTTONS[action]
    # The server rewinds other players to the tick we're drawing them at, so
    # shots land where they looked like they did.
    var seq := Net.send_input(move, _yaw, _pitch, buttons, _interp.render_tick)
    var fired := _prediction.apply(seq, move, _yaw, buttons)
    if fired != P.WEAPON_NONE:
        _recoil = Models.WEAPON_LOOKS[fired].recoil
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
    Models.show_gun(_viewmodel, mine.weapon() if armed else P.WEAPON_NONE)
    _aim_gun()
    _hud.show_crosshair(riding.is_empty())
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
        Models.show_gun(c.get_node("Gun"), s.weapon)
    _update_vehicles()
    _rockets.update(_interp.render_tick)

    if Net.state == Net.State.JOINED:
        _hud.update(_last_tick)
        _hud.set_weapons(mine)
        _hud.set_prompt(_interact_prompt())
        var driving := false
        if not riding.is_empty():
            var inside := _occupants(mine.vehicle)
            driving = not inside.is_empty() and inside[0] == Net.player_id
        _hud.set_vehicle(riding, driving)
        _hud.set_stats("player %d  tick %d  ack %d  rtt %d ms  players %d\npred error %.1f cm (max %.1f, %d misses)" % [
            Net.player_id, _last_tick, _last_ack, Net.rtt_ms(), _models.size(),
            _prediction.last_error * 100, _prediction.max_error * 100, _prediction.mispredictions])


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
        Models.paint(_models[id], _int_to_colour(colour))


func _remember_colour() -> void:
    _colour_chosen = true
    var cfg := ConfigFile.new()
    cfg.load(SETTINGS_PATH)  # Missing on first run; that's fine.
    cfg.set_value("player", "colour", _colour_to_int(_colour_picker.color))
    cfg.save(SETTINGS_PATH)


## A player's colour from the server, grey until it says.
func _colour_of(id: int) -> Color:
    return _int_to_colour(_colours.get(id, 0x808080))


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
            _hud.flash(Hud.HEAL_FLASH)
        _health = e.health
        _hud.set_health(_health, e.alive)


func _on_shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int, _headshot: bool, weapon: int, vehicle: int) -> void:
    if hit >= 0:
        # Our own model isn't drawn, so neither is our blood.
        if hit != Net.player_id:
            _effects.bleed(end, (end - origin).normalized())
    elif vehicle >= 0 or origin.distance_to(end) < P.WEAPON_RANGE - 0.01:
        # Short of full range with nobody hit means it stopped on a wall.
        _effects.spark(end, (end - origin).normalized())
    # Our own tracer was drawn when we fired.
    if shooter == Net.player_id:
        return
    var look: Dictionary = Models.WEAPON_LOOKS[weapon]
    _effects.tracer(origin, end, look.tracer, look.tracer_seconds)


## Gibs where the victim is drawn, which is inside their vehicle if in
## one. Our own model isn't drawn, so ours go where we stand.
func _on_killed(_killer: int, victim: int, _cause: int) -> void:
    if victim == Net.player_id:
        _effects.gib(_prediction.render_pos(), _colour_of(victim))
        return
    var s := _interp.sample(victim)
    if not s.is_empty():
        _effects.gib(s.pos, _colour_of(victim))


func _on_disconnected() -> void:
    for c in _models.values():
        c.queue_free()
    _models.clear()
    _names.clear()
    _colours.clear()
    _interp.clear()
    _prediction = Prediction.new()
    _has_snapshot = false
    _pickups.clear()
    _pickup_nodes.clear()
    _health_nodes.clear()
    _vehicle_models.clear()
    _latest_entities.clear()
    _riding = -1
    _recoil = 0.0
    _trauma = 0.0
    if _map_node != null:
        _map_node.queue_free()
        _map_node = null
    Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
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
    var look: Dictionary = Models.WEAPON_LOOKS[weapon]
    # From the end of the viewmodel's barrel, so it isn't a dot.
    var muzzle := _viewmodel.transform * Vector3(0, 0, Models.GRIP_BACK - look.size.z)
    _effects.tracer(eye + aim * muzzle, eye + dir * dist, look.tracer.lightened(0.3), look.tracer_seconds)


func _on_map_loaded(map, mode: String) -> void:
    _prediction.map = map
    _vehicle_models.clear()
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
    floor_mesh.material_override = Models.checker(Color(0.35, 0.37, 0.4), Color(0.5, 0.52, 0.55))
    _map_node.add_child(floor_mesh)

    var box_mat := Models.checker(Color(0.55, 0.45, 0.35), Color(0.65, 0.55, 0.42))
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
        var gun := Models.gun()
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
        var node := Models.health_pack()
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
        Models.show_gun(node.get_node("Gun"), w, true)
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


func _on_spawned(id: int, _pos: Vector3, yaw: float) -> void:
    if id == Net.player_id:
        _yaw = yaw
        _pitch = 0.0


## What an interact press would do, as the prompt under the crosshair: ""
## for nothing.
func _interact_prompt() -> String:
    var me := _prediction.state
    var target := _interact_target()
    var key := "X" if _using_pad else "E"
    if target.has("exit"):
        return "[%s] get out" % key
    if target.has("vehicle"):
        var kind: String = P.VEHICLES[_interp.latest_vehicles()[target.vehicle].kind].name
        var driven := not _occupants(target.vehicle).is_empty()
        return "[%s] %s the %s" % [key, "ride in" if driven else "drive", kind]
    if target.has("weapon"):
        var weapon_name: String = P.WEAPONS[_pickups[target.weapon]].name
        if me.weapons.has(P.WEAPON_NONE):
            return "[%s] pick up %s" % [key, weapon_name]
        return "[%s] swap %s for %s" % [key, P.WEAPONS[me.weapon()].name, weapon_name]
    return ""


## Places your gun between the hip and the middle of the view, by how far
## the camera has zoomed, with the recoil on top.
func _aim_gun() -> void:
    var weapon: int = _viewmodel.get_meta("weapon")
    if weapon == P.WEAPON_NONE:
        return
    var zoom := clampf(inverse_lerp(_fov, ZOOM_FOV, _camera.fov), 0.0, 1.0) if _fov > ZOOM_FOV else 0.0
    var sights := Vector3(0.0, -Models.WEAPON_LOOKS[weapon].size.y / 2 * VIEWMODEL_SCALE - ADS_DROP, ADS_GRIP_Z)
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


## Returns the model for a player, creating it on first use. Remote models
## stay hidden until _process places them; your own is never shown because
## the camera sits inside it.
func _model(id: int) -> Node3D:
    if _models.has(id):
        return _models[id]
    var root := Models.player()
    root.get_node("Label").text = _names.get(id, "player %d" % id)
    Models.paint(root, _colour_of(id))
    root.visible = false
    add_child(root)
    _models[id] = root
    return root


## Returns the model for a vehicle, creating it on first use, hidden until
## _update_vehicles places it.
func _vehicle_model(id: int, kind: int) -> Node3D:
    if _vehicle_models.has(id):
        return _vehicle_models[id]
    var root := Models.vehicle(kind)
    root.set_meta("colour", -1)
    root.visible = false
    _map_node.add_child(root)
    _vehicle_models[id] = root
    return root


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


func _on_vehicle_destroyed(id: int, pos: Vector3) -> void:
    if _vehicle_models.has(id):
        _vehicle_models[id].hide()
    _effects.explode(pos, Effects.VEHICLE_BLAST_SIZE)


## Flashes the screen red and shakes the view, harder for a bigger hit.
func _hurt(damage: int) -> void:
    _hud.flash(Hud.HURT_FLASH)
    _trauma = minf(_trauma + damage / SHAKE_DAMAGE, 1.0)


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


func _build_world() -> void:
    _effects = Effects.new()
    _effects.name = "Effects"
    add_child(_effects)
    _rockets = Rockets.new()
    _rockets.name = "Rockets"
    _rockets.effects = _effects
    add_child(_rockets)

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
    _viewmodel = Models.gun()
    _viewmodel.position = VIEWMODEL_GRIP
    _viewmodel.scale = Vector3.ONE * VIEWMODEL_SCALE
    _camera.add_child(_viewmodel)


func _build_ui() -> void:
    _hud = Hud.new()
    _hud.name = "Hud"
    _hud.names = _names
    add_child(_hud)

    # The connect screen, over the HUD.
    var layer := CanvasLayer.new()
    add_child(layer)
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
