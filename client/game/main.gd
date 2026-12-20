extends Node3D
## Game client: a connect screen, then the server's map. Your own player is
## predicted locally and reconciled against snapshots. Remote players render
## DELAY_TICKS in the past, interpolated between snapshots. The server decides
## all hits; the local tracer is only a visual.
##
## This script keeps what the parts share (prediction, interpolation, the
## players and vehicles, where we aim), turns input into Input messages, and
## handles the server messages that touch more than one part. The parts:
##   menu.gd        the connect screen
##   escape_menu.gd the Escape menu: leave or quit, graphics, sound and controls
##   settings.gd    what the player set, saved between runs
##   hud.gd         health, weapons, prompts, kill feed, scoreboard
##   camera_rig.gd  the camera, zoom, recoil, shake and the gun in hand
##   spectator.gd   where the camera goes while spectating
##   level.gd       the drawn map, weapon pads, health packs and barrels
##   rockets.gd     rockets in flight
##   grenades.gd    grenades on their way
##   objectives.gd  the mode's flags, points and turkey marker
##   effects.gd     tracers, explosions, blood, gibs and sparks
##   sounds.gd      sound effects
##   footsteps.gd   when feet hit the ground, for their sounds
##   models.gd      builders for players, guns, vehicles, health packs and barrels
##   net_stats.gd   frame and network timing for the debug text
##   controls.gd    input bindings
##
## Auto-connect from the command line (--colour is optional, RRGGBB hex;
## --spectate watches instead of playing; --id UUID plays as someone other
## than the settings' player):
##   godot --path client -- --connect 127.0.0.1:7777 --name ada --colour 3366cc
##
## A spectator has no player of its own. It flies a free camera, or follows
## a player through their eyes or over their shoulder (see spectator.gd),
## and sends no input.
##
## The controls are listed in game/controls.gd.

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")
const Prediction := preload("res://game/prediction.gd")
const Interpolation := preload("res://game/interpolation.gd")
const Controls := preload("res://game/controls.gd")
## How far behind the eye your own body is (see _draw_me).
const OWN_BODY_BACK := 0.4
const Effects := preload("res://game/effects.gd")
const Sounds := preload("res://game/sounds.gd")
const Footsteps := preload("res://game/footsteps.gd")
const Models := preload("res://game/models.gd")
const Rockets := preload("res://game/rockets.gd")
const Grenades := preload("res://game/grenades.gd")
const Objectives := preload("res://game/objectives.gd")
const Hud := preload("res://game/hud.gd")
const Menu := preload("res://game/menu.gd")
const EscapeMenu := preload("res://game/escape_menu.gd")
const Settings := preload("res://game/settings.gd")
const Level := preload("res://game/level.gd")
const CameraRig := preload("res://game/camera_rig.gd")
const Spectator := preload("res://game/spectator.gd")
const NetStats := preload("res://game/net_stats.gd")

## Radians per pixel at a mouse sensitivity of 1.
const MOUSE_SENSITIVITY := 0.0025
## Radians per second with the right stick all the way over, at a look
## speed of 1.
const STICK_LOOK_SPEED := 3.0
## A propeller with someone in its plane turns this many radians a second.
const PROP_SPIN := 40.0
## Seconds between refreshes of the debug text. Setting a label lays it out
## again, and most of the numbers only change once a second anyway.
const STATS_INTERVAL := 0.25

## Where we aim. The camera adds recoil and shake on top only as drawn.
var _yaw := 0.0
var _pitch := 0.0
var _prediction := Prediction.new()
var _spectator := Spectator.new()
var _interp := Interpolation.new()
var _footsteps := Footsteps.new()
var _net_stats := NetStats.new()
var _health := P.MAX_HEALTH
var _names := {}  # player_id -> String
var _colours := {}  # player_id -> 0xRRGGBB, from the server
var _teams := {}  # player_id -> team ID, from the scoreboard; missing outside team modes
var _models := {}  # player_id -> Node3D
## Vehicle models by vehicle ID. They live under the level, which drops
## them when the map changes.
var _vehicle_models := {}  # id -> Node3D
## Players from the newest snapshot.
var _latest_entities: Array = []
## Who's in each vehicle by the newest snapshot: vehicle ID -> player IDs
## in seat order, the driver first. Empty vehicles aren't listed.
var _occupants_by_vehicle := {}
## The vehicle we were in at the last snapshot, or -1, to notice getting in.
var _riding := -1
## Whether the last input came from a gamepad, for the interact prompt.
var _using_pad := false
## Holding a stick in is awkward, so on a gamepad clicking the left stick
## sprints until we stop going forward, and clicking the right one crouches
## until it's clicked again. With toggle crouch or toggle zoom set, a key or
## mouse button does the same for those.
var _pad_sprint := false
var _crouch_on := false
var _zoom_on := false
## Whether the camera is behind us this frame (the display/third_person
## setting, on foot and not zooming).
var _third_person := false
var _last_tick := 0
var _last_ack := 0
## The server tick the gun of a vehicle we drove last fired on, or -1, to
## show it reloading.
var _gun_fired_tick := -1
## What we carried at the last snapshot, to notice pickups (see
## _check_pickup).
var _carried := {}
var _has_snapshot := false
## Our entity from the newest snapshot and that snapshot's ack, until
## `_process` reconciles against them. A slow frame can take in two or
## three snapshots, and only the last one's result counts, so the unacked
## inputs are replayed once a frame instead of once a snapshot.
var _own_entity := {}
var _own_ack := 0
var _stats_wait := 0.0
var _settings := Settings.new()
## What interact is bound to first, as the prompt names it: [keyboard or
## mouse, gamepad].
var _interact_keys := ["", ""]

var _camera: CameraRig
var _sun: DirectionalLight3D
var _env: Environment
var _effects: Effects
var _sounds: Sounds
var _rockets: Rockets
var _grenades: Grenades
var _objectives: Objectives
var _hud: Hud
var _menu: Menu
var _escape_menu: EscapeMenu
var _level: Level


func _ready() -> void:
    _settings.read()
    if P.uuid_bytes(_settings.get_value("player/id")).is_empty():
        _settings.set_value("player/id", P.new_uuid())
        _settings.write()
    Net.user_id = _settings.get_value("player/id")
    _build_world()
    _build_ui()
    _apply_settings()
    _settings.changed.connect(_apply_settings)
    _effects.exploded.connect(_camera.blast)
    Net.welcomed.connect(_on_welcomed)
    Net.player_joined.connect(_on_player_joined)
    Net.player_colour.connect(_on_player_colour)
    Net.player_renamed.connect(_on_player_renamed)
    Net.player_left.connect(_on_player_left)
    Net.scoreboard.connect(_on_scoreboard)
    Net.snapshot_received.connect(_on_snapshot)
    Net.shot_fired.connect(_on_shot_fired)
    Net.killed.connect(_on_killed)
    Net.map_loaded.connect(_on_map_loaded)
    Net.spawned.connect(_on_spawned)
    Net.vehicle_destroyed.connect(_on_vehicle_destroyed)
    Net.barrel_exploded.connect(_on_barrel_exploded)
    Net.rocket_fired.connect(_on_rocket_fired)
    Net.disconnected.connect(_on_disconnected)
    _menu.apply_cmdline()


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
        var turn: Vector2 = event.relative * MOUSE_SENSITIVITY * _settings.get_value("mouse/sensitivity") * _camera.look_scale()
        if _settings.get_value("mouse/invert_y"):
            turn.y = -turn.y
        _yaw = wrapf(_yaw - turn.x, -PI, PI)
        _pitch = clampf(_pitch - turn.y, -P.MAX_PITCH, P.MAX_PITCH)
    elif event is InputEventJoypadButton and event.is_action_pressed("sprint"):
        _pad_sprint = true
        _crouch_on = false
    elif event is InputEventJoypadButton and event.is_action_pressed("crouch"):
        _crouch_on = not _crouch_on
    elif not captured:
        if event is InputEventMouseButton and event.pressed and not _escape_menu.is_open():
            Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
            get_viewport().set_input_as_handled()
    elif Net.spectating:
        _spectator_input(event)
    elif event.is_action_pressed("third_person"):
        _settings.set_value("display/third_person", not _settings.get_value("display/third_person"))
    elif (event is InputEventKey or event is InputEventMouseButton) and event.is_action_pressed("crouch"):
        if _settings.get_value("mouse/toggle_crouch"):
            _crouch_on = not _crouch_on
    elif (event is InputEventKey or event is InputEventMouseButton) and event.is_action_pressed("zoom"):
        if _settings.get_value("mouse/toggle_zoom"):
            _zoom_on = not _zoom_on


## Applies a changed setting, or all of them for an empty `key`. Some need
## the window and renderer, some the camera, sun, HUD or bindings; looking
## and toggles read theirs as they go.
func _apply_settings(key := "") -> void:
    _settings.apply_display(get_window(), key)
    _camera.base_fov = _settings.get_value("display/fov")
    _effects.gore = _settings.get_value("display/gore")
    _sounds.volume = _settings.get_value("audio/volume")
    _sun.shadow_enabled = _settings.get_value("display/shadows") > 0
    if not _settings.get_value("display/show_stats"):
        _hud.set_stats("")
    if key.is_empty() or key.begins_with("keys/") or key.begins_with("buttons/") or key == "gamepad/deadzone":
        Controls.apply(_settings)
        for device in [Controls.KEYS, Controls.PAD]:
            var bound := Controls.bindings(_settings, "interact", device)
            _interact_keys[device] = Controls.binding_text(bound[0] if not bound.is_empty() else "")
    if not _settings.get_value("mouse/toggle_crouch"):
        _crouch_on = false
    if not _settings.get_value("mouse/toggle_zoom"):
        _zoom_on = false


func _notification(what: int) -> void:
    if what == NOTIFICATION_WM_CLOSE_REQUEST:
        _settings.write()


func _physics_process(_delta: float) -> void:
    if Net.state != Net.State.JOINED or Net.map == null or not _has_snapshot or Net.spectating:
        _net_stats.tick(false)
        return
    var move := Vector2.ZERO
    var buttons := 0
    var in_vehicle := _prediction.state.vehicle >= 0
    if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        if in_vehicle:
            # The server reads these as steering and throttle while we drive.
            move = Vector2(Input.get_axis("steer_left", "steer_right"), Input.get_axis("reverse", "accelerate"))
        else:
            move = Input.get_vector("move_left", "move_right", "move_back", "move_forward")
        for action in Controls.BUTTONS:
            # In a vehicle the right trigger drives, so its gun has its own action.
            var held: String = "vehicle_fire" if in_vehicle and action == "fire" else action
            # just_pressed catches a click or tap that ends between ticks,
            # and mouse wheel steps, which never stay pressed.
            if Input.is_action_pressed(held) or Input.is_action_just_pressed(held):
                buttons |= Controls.BUTTONS[action]
        _pad_sprint = _pad_sprint and move.y > 0.0
        if _pad_sprint:
            buttons |= P.BTN_SPRINT
        if _crouch_on:
            buttons |= P.BTN_CROUCH
        # Aiming down the sights, which slows us and steadies our shots.
        if not in_vehicle and _prediction.state.weapon() != P.WEAPON_NONE \
                and (Input.is_action_pressed("zoom") or _zoom_on):
            buttons |= P.BTN_ZOOM
    # The server rewinds other players to the tick we're drawing them at, so
    # shots land where they looked like they did.
    var aim := _aim()
    var seq := Net.send_input(move, aim.x, aim.y, buttons, _interp.render_tick)
    _net_stats.tick(seq != 0)
    var fired := _prediction.apply(seq, move, _yaw, buttons)
    if fired != P.WEAPON_NONE:
        _camera.kick(fired)
        _sounds.play(P.WEAPONS[fired].name)
        if not P.WEAPONS[fired].rocket:
            _local_tracer(fired, seq)
    var was := _prediction.prev_state
    var now := _prediction.state
    # A reload counts down to 0; swapping or dying cuts it off from higher.
    if was.reload == 0 and now.reload > 0:
        _sounds.play("reload")
    elif was.reload == 1 and now.reload == 0:
        _sounds.play("reload_done")
    if now.grenades < was.grenades:
        _sounds.play("throw")


func _process(delta: float) -> void:
    _net_stats.frame(delta)
    # Net is an autoload, so it has already handled this frame's packets.
    if not _own_entity.is_empty():
        _prediction.reconcile(_own_entity, _own_ack)
        _own_entity = {}
    if Net.state == Net.State.JOINED and Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        var look := Input.get_vector("look_left", "look_right", "look_up", "look_down")
        # Squared, so small stick movements aim finely.
        look *= look.length() * STICK_LOOK_SPEED * _settings.get_value("gamepad/look_speed") * delta * _camera.look_scale()
        if _settings.get_value("gamepad/invert_y"):
            look.y = -look.y
        _yaw = wrapf(_yaw - look.x, -PI, PI)
        _pitch = clampf(_pitch - look.y, -P.MAX_PITCH, P.MAX_PITCH)
    _interp.advance(delta)
    if Net.spectating:
        _spectate(delta)
        return
    var mine := _prediction.state
    var riding := _interp.sample_vehicle(mine.vehicle) if mine.vehicle >= 0 else {}
    var driving := not riding.is_empty() and _driving(mine.vehicle)
    var gun = P.VEHICLES[riding.kind].gun if driving else null
    # Sprinting lowers the gun (the camera rig draws it held low) and stops zooming.
    var armed := Net.state == Net.State.JOINED and mine.alive and riding.is_empty()
    _zoom_on = _zoom_on and armed and not mine.sprinting
    var zoomed := armed and not mine.sprinting and Input.mouse_mode == Input.MOUSE_MODE_CAPTURED and (Input.is_action_pressed("zoom") or _zoom_on)
    # Zooming looks through our own eyes, along the sights or the scope.
    _third_person = armed and not zoomed and _settings.get_value("display/third_person")
    _draw_me(delta, armed)
    if _third_person:
        _camera.third_person(_prediction.render_eye(), _yaw, _pitch, delta)
    elif riding.is_empty():
        _camera.first_person(_prediction.render_eye(), _yaw, _pitch)
    elif gun != null:
        _camera.aim_chase(riding, _yaw, _pitch)
    else:
        _camera.chase(riding, _yaw, _pitch)
    # The gun in front of the camera is only for our own eyes; third person
    # shows the one our model holds.
    var in_hand := armed and not _third_person
    _camera.sleeves.albedo_color = _colour_of(Net.player_id)
    _camera.update(delta, mine.weapon() if in_hand else P.WEAPON_NONE, zoomed, in_hand and mine.sprinting,
            Models.reload_progress(mine.weapon(), mine.reload) if in_hand else -1.0, mine.grenades if in_hand else -1)
    # Aiming down the sights, the gun's own sights take the crosshair's place.
    _hud.show_crosshair((riding.is_empty() or gun != null) and _camera.aiming() < 0.5)
    _hud.show_scope(_camera.scope())
    # A plane's guns fire along its nose, which turns toward the crosshair
    # but takes a while to get there.
    var ahead: Vector3 = riding.pos + riding.rot * Vector3.FORWARD * P.WEAPONS[gun.weapon].range if gun != null else Vector3.ZERO
    var marked: bool = gun != null and gun.turret == null and not _camera.is_position_behind(ahead)
    _hud.show_gun_marker(marked, _camera.unproject_position(ahead) if marked else Vector2.ZERO)

    _draw_others(delta)

    if Net.state == Net.State.JOINED:
        _hud.update(_last_tick)
        _hud.set_weapons(mine)
        _hud.set_prompt(_interact_prompt())
        # Only guns slower than a shot a second say when they're ready.
        var reload := -1.0
        if gun != null and gun.fire_interval >= P.TICK_RATE:
            var ready_tick: int = _gun_fired_tick + gun.fire_interval if _gun_fired_tick >= 0 else 0
            reload = maxf(ready_tick - _last_tick, 0) / float(P.TICK_RATE)
        _hud.set_vehicle(riding, driving, reload)
        _update_stats(delta)


## A spectator's frame: fly or follow, then draw everyone.
func _spectate(delta: float) -> void:
    if Input.mouse_mode == Input.MOUSE_MODE_CAPTURED:
        var move := Input.get_vector("move_left", "move_right", "move_back", "move_forward")
        var rise := Input.get_axis("crouch", "jump")
        _spectator.fly(delta, move, rise, Input.is_action_pressed("sprint"), _yaw, _pitch)
    _spectator.place(_camera, _interp, _yaw, _pitch)
    _camera.sleeves.albedo_color = _colour_of(_spectator.following)
    var watched := _interp.sample(_spectator.inside()) if _spectator.inside() >= 0 else {}
    var weapon := _spectator.weapon(_interp)
    var armed := weapon != P.WEAPON_NONE
    _camera.update(delta, weapon, _spectator.zoomed(_interp), _spectator.sprinting(_interp),
            Models.reload_progress(weapon, watched.reload) if armed else -1.0, watched.grenades if armed else -1)
    _hud.show_scope(0.0)
    _draw_others(delta)
    _hud.update(_last_tick)
    _hud.set_watching(_spectator.describe(_names))
    _update_stats(delta)


## Fire follows the next player and zoom the one before, with the free
## camera between the last and the first; interact goes straight back to
## flying free, and swap or third person switches between their eyes and
## over the shoulder.
func _spectator_input(event: InputEvent) -> void:
    var was := _spectator.following
    if event.is_action_pressed("fire") or event.is_action_pressed("zoom"):
        _spectator.follow_next(_names.keys(), -1 if event.is_action_pressed("zoom") else 1)
    elif event.is_action_pressed("interact"):
        _spectator.following = -1
    elif event.is_action_pressed("swap") or event.is_action_pressed("third_person"):
        _spectator.first_person = not _spectator.first_person
    if was >= 0 and _spectator.following < 0:
        var look: Array = _spectator.fly_free(_camera)
        _yaw = look[0]
        _pitch = look[1]


## Your own body, seen looking down: the model where prediction has you,
## with everything OWN_BODY_BACK behind the eye and the legs at the front of
## the body, so looking down shows your legs (swinging out ahead as you walk)
## and the front of your body rather than the tops of your shoulders, and
## looking ahead shows nothing. The head, gun and arms only cast
## shadows, since the camera is inside the head and draws its own gun and
## arms. Upright even sprinting, since the camera doesn't lean.
## In third person it's drawn whole, the way everyone else sees us.
func _draw_me(delta: float, on: bool) -> void:
    if not _models.has(Net.player_id):
        return
    var me: Node3D = _models[Net.player_id]
    me.visible = on
    var mine := _prediction.state
    var throw := Models.throwing(me, mine.grenades if on else -1, delta)
    if not on:
        _footsteps.forget(Net.player_id)
        return
    var pos := _prediction.render_pos()
    _feet(Net.player_id, pos, mine.vel_y == 0.0, mine.sprinting, mine.crouched, delta)
    Models.swing_legs(me, pos - me.position, delta)
    Models.show_gun(me.get_node("Upper/Gun"), P.WEAPON_NONE if mine.sprinting else mine.weapon())
    Models.pose(me, mine.sprinting and _third_person, mine.crouched, false, delta, Models.reload_progress(mine.weapon(), mine.reload), throw)
    me.position = pos
    me.rotation = Vector3(0.0, _yaw, 0.0)
    me.get_node("Upper").position.z = 0.0 if _third_person else OWN_BODY_BACK
    for leg in ["LeftLeg", "RightLeg"]:
        me.get_node(leg).position.z = 0.0 if _third_person else OWN_BODY_BACK - P.BODY_HALF_DEPTH + Models.LEG_SIZE.z / 2
    me.get_node("Label").visible = false
    var body := me.get_node("Upper/Body")
    var shadow := GeometryInstance3D.SHADOW_CASTING_SETTING_ON if _third_person else GeometryInstance3D.SHADOW_CASTING_SETTING_SHADOWS_ONLY
    for mesh: MeshInstance3D in me.get_node("Upper").find_children("*", "MeshInstance3D", true, false):
        if mesh != body:
            mesh.cast_shadow = shadow


## Places every other player's model where interpolation draws them, and
## the vehicles, rockets and grenades.
func _draw_others(delta: float) -> void:
    for id in _models:
        if id == Net.player_id:
            continue
        var c: Node3D = _models[id]
        if id == _spectator.inside():
            c.visible = false
            continue
        var s := _interp.sample(id)
        # Players in vehicles are out of sight inside, and the dead leave no body.
        c.visible = not s.is_empty() and s.vehicle < 0 and s.alive
        var throw := Models.throwing(c, s.grenades if c.visible else -1, delta)
        if not c.visible:
            _footsteps.forget(id)
            continue
        _feet(id, s.pos, Net.map != null and Footsteps.on_ground(Net.map, s.pos), s.sprinting, s.crouched, delta)
        Models.swing_legs(c, s.pos - c.position, delta)
        Models.show_gun(c.get_node("Upper/Gun"), P.WEAPON_NONE if s.sprinting else s.weapon)
        Models.pose(c, s.sprinting, s.crouched, s.zoomed, delta, Models.reload_progress(s.weapon, s.reload), throw)
        c.position = s.pos
        c.rotation = Vector3(0.0, s.yaw, 0.0)
    _update_vehicles(delta)
    _rockets.update(_interp.render_tick)
    _grenades.update(_interp.render_tick)


## Footsteps and landings for player `id` drawn at `pos`: ours without a
## position and a touch quieter, everyone else's from their feet. Sprinting
## is louder, and crouched steps hardly carry.
func _feet(id: int, pos: Vector3, grounded: bool, sprinting: bool, crouched: bool, delta: float) -> void:
    var what := _footsteps.update(id, pos, grounded, sprinting, crouched, delta)
    if what.is_empty():
        return
    var db := 3.0 if sprinting else -8.0 if crouched else 0.0
    if id == Net.player_id:
        _sounds.play(what, "", db - 2.0)
    else:
        _sounds.play_at(what, pos, "feet %d" % id, db)


func _update_stats(delta: float) -> void:
    _stats_wait -= delta
    if _stats_wait <= 0.0 and _settings.get_value("display/show_stats"):
        _stats_wait = STATS_INTERVAL
        _show_stats()


## The debug text in the top left.
func _show_stats() -> void:
    var s := _net_stats
    _hud.set_stats("\n".join([
        "%d fps  frame %.1f ms (max %.1f)  physics %d/s  inputs %d/s" % [
            s.fps, s.frame_ms, s.max_frame_ms, s.tick_hz, s.input_hz],
        "player %d  players %d  tick %d  ack %d  drawing %.1f ticks behind" % [
            Net.player_id, _models.size(), _last_tick, _last_ack, _last_tick - _interp.render_tick],
        "rtt %d ms (±%d)  snapshots %d/s  lost %d  max gap %.0f ms" % [
            Net.rtt_ms(), Net.rtt_variance_ms(), s.snapshot_hz, s.snapshots_lost, s.max_snapshot_gap_ms],
        "pred error %.1f cm (max %.1f, %d misses)" % [
            _prediction.last_error * 100, _prediction.max_error * 100, _prediction.mispredictions],
    ]))


func _on_welcomed(_player_id: int) -> void:
    _has_snapshot = false
    _net_stats.reset_snapshots()
    _hud.spectating = Net.spectating
    if not _escape_menu.is_open():
        Input.mouse_mode = Input.MOUSE_MODE_CAPTURED


func _on_player_joined(id: int, player_name: String, colour: int) -> void:
    _names[id] = player_name
    _set_colour(id, colour)
    _model(id).get_node("Label").text = player_name


## A player changed their name. When it's ours, the menu shows it, and saves
## it for next time if we're the settings' player (not --id's).
func _on_player_renamed(id: int, player_name: String) -> void:
    _names[id] = player_name
    _model(id).get_node("Label").text = player_name
    if id == Net.player_id:
        _menu.set_player_name(player_name, Net.user_id == _settings.get_value("player/id"))


## The server switched a player's colour, e.g. to the one saved for their
## name. When it's ours, the menu picks it up for next time.
func _on_player_colour(id: int, colour: int) -> void:
    _set_colour(id, colour)
    if id == Net.player_id:
        _menu.set_colour(colour)


func _set_colour(id: int, colour: int) -> void:
    _colours[id] = colour
    if _models.has(id):
        Models.paint(_models[id], _colour_of(id))


## Teams for the models: in a team mode everyone is drawn in their team's
## colour, and teammates' name tags show through walls.
func _on_scoreboard(rows: Array, _team_scores: Array) -> void:
    var teams := {}
    for row in rows:
        if row.team >= 0:
            teams[row.player_id] = row.team
    if teams == _teams:
        return
    _teams = teams
    for id in _models:
        _style_model(id)


## A player's colour: their team's in a team mode, or else theirs from the
## server, grey until it says.
func _colour_of(id: int) -> Color:
    if _teams.has(id):
        return Models.colour(P.TEAMS[_teams[id]].colour)
    return Models.colour(_colours.get(id, 0x808080))


func _style_model(id: int) -> void:
    var model: Node3D = _models[id]
    Models.paint(model, _colour_of(id))
    var label: Label3D = model.get_node("Label")
    label.no_depth_test = _teams.has(id) and _teams.get(id) == _teams.get(Net.player_id, -1)


func _on_player_left(id: int) -> void:
    _names.erase(id)
    if _spectator.following == id:
        _spectator.fly_free(_camera)
    _footsteps.forget(id)
    if _models.has(id):
        _models[id].queue_free()
        _models.erase(id)


func _on_snapshot(tick: int, last_input_seq: int, entities: Array, vehicles: Array) -> void:
    _last_tick = tick
    _last_ack = last_input_seq
    _interp.push(tick, entities, vehicles)
    _net_stats.snapshot(tick)
    _latest_entities = entities
    _find_occupants(entities)
    # A spectator has no entity of its own to wait for.
    _has_snapshot = _has_snapshot or Net.spectating
    for e in entities:
        _model(e.player_id)
        if e.player_id != Net.player_id:
            continue
        # Getting in, the camera starts out behind the vehicle, and its gun's
        # reload is unknown.
        if e.vehicle >= 0 and _riding < 0:
            _gun_fired_tick = -1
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
            _own_entity = e
            _own_ack = last_input_seq
        if e.health < _health:
            _hurt(_health - e.health)
        elif e.health > _health and _health > 0:
            # A health pack. Respawning comes up from 0 and doesn't count.
            _hud.flash(Hud.HEAL_FLASH)
            _sounds.play("heal")
        _check_pickup(e)
        _health = e.health
        _hud.set_health(_health, e.alive)


func _on_shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int, _headshot: bool, weapon: int, vehicle: int) -> void:
    if shooter == Net.player_id and _prediction.state.vehicle >= 0:
        _gun_fired_tick = _last_tick
    _shot_sound(shooter, origin, weapon, "shot %d" % shooter)
    if shooter != Net.player_id:
        _sounds.passed(origin, end, "flyby %d" % shooter)
    if hit >= 0:
        # Our own model isn't drawn, so neither is our blood.
        if hit != Net.player_id:
            _effects.bleed(end, (end - origin).normalized())
            _sounds.play_at("impact_body", end, "body %d" % shooter)
    elif vehicle >= 0 or origin.distance_to(end) < P.WEAPONS[weapon].range - 0.01:
        # Short of full range with nobody hit means it stopped on a wall.
        _effects.spark(end, (end - origin).normalized())
        _sounds.impact(end, "impact %d" % shooter)
        if vehicle < 0:
            _bullet_hole(origin, end)
    # Our own tracer was drawn when we fired, unless a vehicle's gun fired it.
    if shooter == Net.player_id and _prediction.state.vehicle < 0:
        return
    var look: Dictionary = Models.WEAPON_LOOKS[weapon]
    _effects.tracer(origin, end, look.tracer, look.tracer_speed, look.tracer_length)


func _on_rocket_fired(_rocket: int, shooter: int, tick: int, origin: Vector3, _dir: Vector3, _speed: float) -> void:
    if shooter == Net.player_id and _prediction.state.vehicle >= 0:
        _gun_fired_tick = tick
    _shot_sound(shooter, origin, P.WEAPON_ROCKET, "rocket %d" % shooter)


## A shot's sound from where it was fired. Ours on foot played as we fired;
## a vehicle's gun we drive isn't predicted, so it plays now, without a
## position, since we're in it.
func _shot_sound(shooter: int, origin: Vector3, weapon: int, key: String) -> void:
    var sound: String = P.WEAPONS[weapon].name
    if shooter != Net.player_id:
        _sounds.play_at(sound, origin, key)
    elif _prediction.state.vehicle >= 0:
        _sounds.play(sound, key)


## A click when the server gives us a weapon, rounds or a grenade we didn't
## have at the last snapshot. Respawning starts over and doesn't count.
func _check_pickup(e: Dictionary) -> void:
    var spare := 0
    for n in e.spare:
        spare += n
    var carried := {"alive": e.alive, "weapons": e.weapons.duplicate(), "spare": spare, "grenades": e.grenades}
    var was := _carried
    _carried = carried
    if was.is_empty() or not was.alive or not e.alive:
        return
    var new_weapon := false
    for w in e.weapons:
        new_weapon = new_weapon or (w != P.WEAPON_NONE and not was.weapons.has(w))
    if new_weapon or spare > was.spare or e.grenades > was.grenades:
        _sounds.play("pickup")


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
    _teams.clear()
    _interp.clear()
    _footsteps.clear()
    _prediction = Prediction.new()
    _has_snapshot = false
    _own_entity = {}
    _vehicle_models.clear()
    _latest_entities.clear()
    _occupants_by_vehicle.clear()
    _riding = -1
    _gun_fired_tick = -1
    _carried = {}
    _pad_sprint = false
    _crouch_on = false
    _zoom_on = false
    _camera.reset()
    Input.mouse_mode = Input.MOUSE_MODE_VISIBLE


func _on_map_loaded(map, mode: String) -> void:
    _prediction.map = map
    if Net.spectating:
        _pitch = _spectator.reset(map)
        _yaw = 0.0
    _vehicle_models.clear()
    _footsteps.clear()
    _level.build(map, mode)
    _objectives.build(map, mode)
    _set_sky(map.sky)
    _effects.clear_decals()


## Lights the world for the map's `sky`: Godot's default sky and a sun, or a
## dark blue sky, a dim moon and enough blue ambient light to see by, so the
## map's own lights do the rest.
func _set_sky(sky: String) -> void:
    var mat := ProceduralSkyMaterial.new()
    if sky == "night":
        mat.sky_top_color = Color(0.01, 0.015, 0.04)
        mat.sky_horizon_color = Color(0.05, 0.06, 0.1)
        mat.ground_bottom_color = Color(0.01, 0.01, 0.02)
        mat.ground_horizon_color = Color(0.05, 0.06, 0.1)
        mat.sun_angle_max = 2.0
        _env.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
        _env.ambient_light_color = Color(0.32, 0.38, 0.55)
        _env.ambient_light_energy = 0.35
        _sun.rotation = Vector3(deg_to_rad(-35), deg_to_rad(-60), 0)
        _sun.light_color = Color(0.6, 0.7, 1.0)
        _sun.light_energy = 0.18
    else:
        _env.ambient_light_source = Environment.AMBIENT_SOURCE_BG
        _env.ambient_light_energy = 1.0
        _sun.rotation = Vector3(deg_to_rad(-50), deg_to_rad(30), 0)
        _sun.light_color = Color.WHITE
        _sun.light_energy = 1.0
    _env.sky.sky_material = mat


func _on_spawned(id: int, _pos: Vector3, yaw: float) -> void:
    if id == Net.player_id:
        _yaw = yaw
        _pitch = 0.0


## Leaves a bullet hole where a shot from `origin` stopped at `end`, if
## that's on the map's boxes (not a barrel). The wall's facing comes from
## two more rays just beside this one; a third on the other side has to
## land on the same plane, or the shot hit near an edge and it's skipped.
func _bullet_hole(origin: Vector3, end: Vector3) -> void:
    if Net.map == null:
        return
    var dir := (end - origin).normalized()
    var dist := origin.distance_to(end)
    var reach := dist + 0.5
    if absf(Net.map.raycast(origin, dir, reach) - dist) > 0.02:
        return
    var side := dir.cross(Vector3.UP if absf(dir.y) < 0.99 else Vector3.RIGHT).normalized() * 0.01
    var up := dir.cross(side).normalized() * 0.01
    var a: Vector3 = origin + side + dir * Net.map.raycast(origin + side, dir, reach)
    var b: Vector3 = origin + up + dir * Net.map.raycast(origin + up, dir, reach)
    var normal := (a - end).cross(b - end)
    if normal.length_squared() < 1e-10:
        return
    normal = normal.normalized()
    if normal.dot(dir) > 0.0:
        normal = -normal
    var c: Vector3 = origin - side - up + dir * Net.map.raycast(origin - side - up, dir, reach)
    if absf((c - end).dot(normal)) > 0.002:
        return
    _effects.decal(end, normal)


## Draws our own shot from `weapon` on input `seq` at once, rather than
## waiting for the server's.
func _local_tracer(weapon: int, seq: int) -> void:
    # The newest predicted position is where the server will fire from.
    var eye := _prediction.state.pos + Vector3.UP * Movement.eye_height(_prediction.state.crouched)
    # Up a burst's spray, and off by the hip spread, as the server fires it.
    var stats: Dictionary = P.WEAPONS[weapon]
    var stray := Vector2.ZERO if _prediction.state.zoomed else Movement.hip_spread(seq, stats.hip_spread)
    var aim := Basis.from_euler(Vector3(_pitch, _yaw, 0.0))
    var look: Dictionary = Models.WEAPON_LOOKS[weapon]
    var muzzle := eye + aim * _camera.muzzle(weapon)
    if _third_person and _models.has(Net.player_id):
        var held: Node3D = _models[Net.player_id].get_node("Upper/Gun")
        muzzle = held.global_transform * Models.muzzle(weapon)
    # A tracer for each pellet, spread round the aim as the server fires them.
    for i in stats.pellets:
        var off := stray + Movement.pellet_offset(i, stats.pellets, stats.pellet_spread)
        var dir := Movement.aim_dir(_yaw + off.x, minf(_pitch + Movement.spray_pitch(_prediction.state) + off.y, PI / 2))
        var dist: float = Net.map.raycast(eye, dir, stats.range)
        # From the end of the gun in hand, so it isn't a dot.
        _effects.tracer(muzzle, eye + dir * dist, look.tracer.lightened(0.3), look.tracer_speed, look.tracer_length)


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
    for i in _level.pickups.size():
        var w: int = _level.pickups[i]
        # Grenades are taken by walking over them, never picked up.
        if w == P.WEAPON_NONE or w == P.WEAPON_GRENADE or me.weapons.has(w):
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


## Where we aim, as the yaw and pitch to send. Driving a vehicle with a
## turret, the camera is above and behind it, so that's from the turret to
## whatever the middle of the view is on (the map, or its gun's range away),
## and it fires at what the crosshair is on.
func _aim() -> Vector2:
    var mine := _prediction.state
    var v := _interp.sample_vehicle(mine.vehicle) if mine.vehicle >= 0 and _driving(mine.vehicle) else {}
    if v.is_empty() or P.VEHICLES[v.kind].gun == null or P.VEHICLES[v.kind].gun.turret == null:
        return Vector2(_yaw, _pitch)
    var dir := Movement.aim_dir(_yaw, _pitch - CameraRig.TURRET_TILT)
    var target: Vector3 = _camera.position + dir * Net.map.raycast(_camera.position, dir, P.WEAPONS[P.VEHICLES[v.kind].gun.weapon].range)
    var to: Vector3 = target - (v.pos + v.rot * P.VEHICLES[v.kind].gun.turret.pivot)
    return Vector2(atan2(-to.x, -to.z), atan2(to.y, Vector2(to.x, to.z).length()))


## Whether we're driving `vehicle`, by the newest snapshot.
func _driving(vehicle: int) -> bool:
    var inside := _occupants(vehicle)
    return not inside.is_empty() and inside[0] == Net.player_id


## Who's in a vehicle by the newest snapshot: player IDs in seat order, the
## driver first.
func _occupants(vehicle: int) -> Array[int]:
    if _occupants_by_vehicle.has(vehicle):
        return _occupants_by_vehicle[vehicle]
    return []


## Fills `_occupants_by_vehicle` from a snapshot's players, once per
## snapshot rather than every time _occupants is asked.
func _find_occupants(entities: Array) -> void:
    var seats := {}  # vehicle ID -> {seat: player ID}
    for e in entities:
        if e.vehicle >= 0:
            if not seats.has(e.vehicle):
                seats[e.vehicle] = {}
            seats[e.vehicle][e.seat] = e.player_id
    _occupants_by_vehicle.clear()
    for vehicle in seats:
        var keys: Array = seats[vehicle].keys()
        keys.sort()
        var ids: Array[int] = []
        for k in keys:
            ids.append(seats[vehicle][k])
        _occupants_by_vehicle[vehicle] = ids


## What an interact press would do, as the prompt under the crosshair: ""
## for nothing.
func _interact_prompt() -> String:
    var me := _prediction.state
    var target := _interact_target()
    var key: String = _interact_keys[Controls.PAD if _using_pad else Controls.KEYS]
    if target.has("exit"):
        return "[%s] get out" % key
    if target.has("vehicle"):
        var kind: String = P.VEHICLES[_interp.latest_vehicles()[target.vehicle].kind].name
        var driven := not _occupants(target.vehicle).is_empty()
        return "[%s] %s the %s" % [key, "ride in" if driven else "drive", kind]
    if target.has("weapon"):
        var weapon_name: String = P.WEAPONS[_level.pickups[target.weapon]].name
        if me.weapons.has(P.WEAPON_NONE):
            return "[%s] pick up %s" % [key, weapon_name]
        return "[%s] swap %s for %s" % [key, P.WEAPONS[me.weapon()].name, weapon_name]
    return ""


## Where player `id` is drawn now (inside their vehicle if in one), or null
## while they're dead or unknown. Ours is where prediction has us.
func _drawn_at(id: int):
    if id == Net.player_id and not Net.spectating:
        return _prediction.render_pos() if _health > 0 else null
    var s := _interp.sample(id)
    if s.is_empty() or not s.alive:
        return null
    return s.pos


## Returns the model for a player, creating it on first use. Models stay
## hidden until _process places them (yours in _draw_me).
func _model(id: int) -> Node3D:
    if _models.has(id):
        return _models[id]
    var root := Models.player()
    root.get_node("Label").text = _names.get(id, "player %d" % id)
    root.visible = false
    add_child(root)
    _models[id] = root
    _style_model(id)
    return root


## Returns the model for a vehicle, creating it on first use, hidden until
## _update_vehicles places it.
func _vehicle_model(id: int, kind: int) -> Node3D:
    if _vehicle_models.has(id):
        return _vehicle_models[id]
    var root := Models.vehicle(kind)
    root.set_meta("colour", -1)
    root.set_meta("kind", kind)
    root.visible = false
    _level.add_child(root)
    _vehicle_models[id] = root
    return root


## Shows each vehicle in the newest snapshot where interpolation puts it, in
## its colour and with who's inside, with its turret aimed and its
## propeller turning while it's flown, and hides the rest.
func _update_vehicles(delta: float) -> void:
    var present := _interp.latest_vehicles()
    for id in present:
        _vehicle_model(id, present[id].kind)
    for id in _vehicle_models:
        var model: Node3D = _vehicle_models[id]
        var v := _interp.sample_vehicle(id) if present.has(id) else {}
        model.visible = not v.is_empty()
        _sounds.engine(model, model.get_meta("kind"), not v.is_empty() and not _occupants(id).is_empty(),
                v.vel.length() if not v.is_empty() else 0.0, delta)
        if v.is_empty():
            continue
        model.transform = Transform3D(Basis(v.rot), v.pos)
        if model.get_meta("colour") != v.colour:
            model.set_meta("colour", v.colour)
            model.get_meta("paint").albedo_color = Models.colour(v.colour)
        var turret := model.get_node_or_null("Turret")
        if turret != null:
            turret.rotation.y = v.aim.x
            turret.get_node("Barrel").rotation.x = v.aim.y
        var inside := _occupants(id)
        var prop := model.get_node_or_null("Prop")
        if prop != null and not inside.is_empty():
            prop.rotation.z = wrapf(prop.rotation.z + PROP_SPIN * delta, -PI, PI)
        var names := PackedStringArray()
        for player in inside:
            names.append(_names.get(player, "?"))
        var label: Label3D = model.get_node("Label")
        label.text = ", ".join(names)
        label.visible = not names.is_empty() and id != _prediction.state.vehicle


func _on_vehicle_destroyed(id: int, pos: Vector3) -> void:
    if _vehicle_models.has(id):
        _vehicle_models[id].hide()
    _effects.explode(pos, Effects.VEHICLE_BLAST_SIZE)


func _on_barrel_exploded(i: int, pos: Vector3) -> void:
    _level.hide_barrel(i)
    _effects.explode(pos, Effects.ROCKET_BLAST_SIZE)


## Flashes the screen red and shakes the view, harder for a bigger hit.
func _hurt(damage: int) -> void:
    _hud.flash(Hud.HURT_FLASH)
    _camera.shake(damage)
    _sounds.play("hurt")


func _build_world() -> void:
    _level = Level.new()
    _level.name = "Level"
    add_child(_level)
    _effects = Effects.new()
    _effects.name = "Effects"
    add_child(_effects)
    _sounds = Sounds.new()
    _sounds.name = "Sounds"
    _sounds.team_of = func(id: int) -> int: return _teams.get(id, -1)
    add_child(_sounds)
    _rockets = Rockets.new()
    _rockets.name = "Rockets"
    _rockets.effects = _effects
    add_child(_rockets)
    _grenades = Grenades.new()
    _grenades.name = "Grenades"
    _grenades.effects = _effects
    add_child(_grenades)
    _objectives = Objectives.new()
    _objectives.name = "Objectives"
    _objectives.locate = _drawn_at
    add_child(_objectives)

    _env = Environment.new()
    _env.background_mode = Environment.BG_SKY
    _env.sky = Sky.new()
    var world_env := WorldEnvironment.new()
    world_env.environment = _env
    add_child(world_env)

    _sun = DirectionalLight3D.new()
    _sun.shadow_enabled = true
    add_child(_sun)
    _set_sky("day")

    _camera = CameraRig.new()
    _camera.name = "Camera"
    add_child(_camera)


func _build_ui() -> void:
    _hud = Hud.new()
    _hud.name = "Hud"
    _hud.names = _names
    _hud.colour_of = _colour_of
    add_child(_hud)
    _hud.counted.connect(_sounds.counted)

    # The connect screen, over the HUD.
    _menu = Menu.new()
    _menu.name = "Menu"
    _menu.settings = _settings
    add_child(_menu)

    # Over everything, the connect screen too.
    _escape_menu = EscapeMenu.new()
    _escape_menu.name = "EscapeMenu"
    _escape_menu.settings = _settings
    add_child(_escape_menu)
    _menu.settings_pressed.connect(_escape_menu.open)
