extends "res://game/main.gd"
## `just demo`: films one map's shots for the trailer, spectating a round of
## AI bots. Each shot waits for its moment (a bot firing the right gun, a
## tank firing, a plane in the air), films it, and keeps the take only if
## the moment came off: the bot hit someone with it, the tank fired, the
## plane stayed up. A take that didn't is tried again later, on whoever's
## ready then. SHOTS lists each map's shots, by the map's name. Needs a
## server whose lobby fills with bots once a spectator is watching
## (--lobby N).
##
##   godot --path client --scene res://demo/demo.tscn -- --connect ADDR --spectate --name camera
##       --players N [--record DIR]
##
## With --record, ffmpeg records the X display (the window at 0,0) the whole
## way through to DIR/take.mkv, and logs to DIR/ffmpeg.log, whose "start:"
## is the Unix time of the first frame. DIR/cuts.txt gets a line for each
## kept take, "SHOT START END": the shot's index in SHOTS and the take's
## Unix times, for the justfile to cut and join in shot order. It quits
## once every shot is kept, or after BUDGET seconds without the rest.

## Each shot is a Dictionary with its length in `seconds`, and one of:
## - `weapon`: through the eyes of a bot firing it, with the HUD a player
##   would see; with `shoulder`, from over their shoulder instead.
## - `vehicle`: behind and above one being driven (a plane flying, a tank
##   firing).
## - neither: sweeping round the middle of the map at a steady pace, `out`
##   of the way to its edge and `high` times its half size up (plus 4 m),
##   turning `sweep` radians and sinking a little as it goes.
const SHOTS := {
    "vale": [
        {"seconds": 2.0, "out": 0.55, "high": 0.22, "sweep": 0.7},
        {"seconds": 2.2, "vehicle": "plane"},
        {"seconds": 1.6, "weapon": "rifle"},
        {"seconds": 2.0, "vehicle": "tank"},
    ],
    "shipment": [
        {"seconds": 1.8, "out": 0.95, "high": 0.55, "sweep": 0.9},
        {"seconds": 1.6, "weapon": "pistol"},
        {"seconds": 1.4, "weapon": "pistol", "shoulder": true},
    ],
    "dust2": [
        {"seconds": 2.0, "out": 0.7, "high": 0.35, "sweep": 0.8},
        {"seconds": 2.0, "weapon": "sniper"},
        {"seconds": 1.4, "weapon": "rifle", "shoulder": true},
        {"seconds": 1.8, "weapon": "rocket"},
    ],
    "medina": [
        {"seconds": 2.0, "out": 0.55, "high": 0.22, "sweep": 0.7},
        {"seconds": 1.4, "weapon": "rifle"},
        {"seconds": 1.8, "vehicle": "tank"},
        {"seconds": 1.6, "vehicle": "car"},
        {"seconds": 2.2, "out": 0.4, "high": 0.16, "sweep": 0.6},
    ],
}
## Behind a vehicle being filmed: [metres back, up, to the right, and how
## far ahead of it the camera looks], by kind.
const CHASE := {
    P.VEHICLE_CAR: [7.0, 2.2, 1.0, 6.0],
    P.VEHICLE_TANK: [9.0, 3.5, 1.5, 8.0],
    P.VEHICLE_PLANE: [13.0, 2.5, 3.0, 20.0],
}
## A bot is ready for a weapon's shot if it fired it this recently (s), and
## a tank for its shot if it last fired between TANK_READY seconds ago,
## since a bot fighting fires again soon after: a tank once its gun's
## reload of 3 s is up, so inside the take.
const READY := 2.5
const TANK_READY := Vector2(1.0, 2.7)
## How fast the camera turns to a followed player's aim: the fraction of
## the way left after a second is exp(-AIM_EASE).
const AIM_EASE := 8.0
## Ready vehicles: a car this fast (m/s), a plane this fast and this high
## over whatever's under it (m).
const CAR_SPEED := 6.0
const PLANE_SPEED := 15.0
const PLANE_HEIGHT := 6.0
## Each take starts this long after the camera cuts to it, so the camera,
## the gun in hand and the zoom have settled; that part isn't kept.
const SETTLE := 0.3
## Seconds to wait for the bots, and for every shot of the map.
const TIMEOUT := 60.0
const BUDGET := 240.0
## x11grab takes a moment to start.
const RECORD_LEAD := 1.5
## Heights (m) a chase shot rises through to see over a wall before it
## pulls in.
const CLIMBS := [0.0, 1.5, 3.0, 4.5, 6.0]

var _players := 0
var _record := ""
var _ffmpeg := -1
var _phase := P.PHASE_COUNTDOWN
## The shot being filmed, {} between takes; what it's filming (a player or
## vehicle ID), and since when (Unix time).
var _shot := {}
var _subject := -1
var _take_started := 0.0
## Where the wide shot starts round the map (radians).
var _orbit_from := 0.0
## The way the chase shot looks along, eased from the vehicle's nose.
var _chase_dir := Vector3.FORWARD
## When each player last did things, by ID: {weapon ID: fired it on foot,
## "W hit": hit someone with weapon W, vehicle kind name: fired its gun}.
var _did := {}
## Where the camera looks following a player: eased toward their aim, so
## a bot snapping to a target is a smooth turn on screen.
var _follow_aim := Vector2.ZERO


func _ready() -> void:
    super()
    var args := OS.get_cmdline_user_args()
    var i := args.find("--players")
    _players = int(args[i + 1]) if i >= 0 and i + 1 < args.size() else 0
    i = args.find("--record")
    _record = args[i + 1] if i >= 0 and i + 1 < args.size() else ""
    _hud.kill_feed_only = true
    _hud.show_match(false)
    _escape_menu.set_process_input(false)
    Net.match_state.connect(func(phase: int, _ends: int, _limit: int, _winner: int, _team: int) -> void: _phase = phase)
    Net.shot_fired.connect(func(shooter: int, _origin: Vector3, _end: Vector3, hit: int, _head: bool, weapon: int, vehicle: int) -> void:
        _fired(shooter, weapon)
        if hit >= 0 or vehicle >= 0:
            _mark(shooter, "%d hit" % weapon))
    Net.rocket_fired.connect(func(_rocket: int, shooter: int, _tick: int, _origin: Vector3, _dir: Vector3, _speed: float) -> void:
        _fired(shooter, P.WEAPON_ROCKET))
    _direct()


func _process(delta: float) -> void:
    # No recoil and no shaking for hits and blasts.
    _camera.reset()
    super(delta)
    _hud.set_watching("")
    if _shot.is_empty() or Net.map == null:
        return
    if _shot.has("weapon"):
        _eyes(delta)
    elif _shot.has("vehicle"):
        _chase(delta)
    else:
        _wide()


## Input never reaches the take. Godot reads gamepads straight from the
## system, past the off-screen X server, and spectating, a button would
## switch players or open the Escape menu.
func _input(_event: InputEvent) -> void:
    pass


func _unhandled_input(_event: InputEvent) -> void:
    pass


func _direct() -> void:
    if not Net.spectating and not await _until(func() -> bool: return Net.spectating, "to join as a spectator"):
        return
    if not await _until(func() -> bool: return _bots() >= _players and _phase == P.PHASE_PLAYING, "%d bots" % _players):
        return
    var shots: Array = SHOTS.get(Net.map.name, [])
    if shots.is_empty():
        _fail("no shots for map %s" % Net.map.name)
        return
    # The free camera looks over the map meanwhile, as the wide shot would.
    _shot = {"seconds": 1.0, "out": 0.8, "high": 0.4, "sweep": 0.0}
    if not _record.is_empty():
        _ffmpeg = OS.create_process("sh", ["-c", 'log=$1; shift; exec "$@" 2>"$log"', "sh",
            _record.path_join("ffmpeg.log"), "ffmpeg", "-hide_banner", "-nostats", "-y",
            "-f", "x11grab", "-draw_mouse", "0", "-framerate", "30",
            "-video_size", "%dx%d" % [get_window().size.x, get_window().size.y], "-i", OS.get_environment("DISPLAY"),
            "-c:v", "libx264", "-preset", "ultrafast", "-crf", "14", _record.path_join("take.mkv")])
        if _ffmpeg < 0:
            _fail("couldn't start ffmpeg")
            return
    # Long enough for ffmpeg to start, and the bots to find each other.
    await _wait(maxf(RECORD_LEAD, 4.0))
    var cuts := PackedStringArray()
    # Shots still to get, in the order to try them; one that didn't come
    # off goes to the back.
    var left := range(shots.size())
    var give_up := _now() + BUDGET
    while not left.is_empty() and _now() < give_up:
        var next := -1
        var subject := -1
        for i in left:
            subject = _ready_for(shots[i])
            # A wide shot is always ready, so it waits till nothing else is.
            if subject >= 0 and (shots[i].has("weapon") or shots[i].has("vehicle")):
                next = i
                break
        if next < 0:
            for i in left:
                if not shots[i].has("weapon") and not shots[i].has("vehicle"):
                    next = i
                    subject = 0
                    break
        if next < 0:
            await get_tree().process_frame
            continue
        var take: Array = await _film(shots[next], subject)
        left.erase(next)
        if take.is_empty():
            left.append(next)
            continue
        print("kept shot %d %s" % [next, shots[next]])
        cuts.append("%d %.3f %.3f" % [next, take[0], take[1]])
    for i in left:
        push_warning("demo: on %s, never got shot %d %s" % [Net.map.name, i, shots[i]])
    if _ffmpeg >= 0:
        OS.execute("kill", ["-INT", str(_ffmpeg)])
        while OS.is_process_running(_ffmpeg):
            await get_tree().process_frame
        var f := FileAccess.open(_record.path_join("cuts.txt"), FileAccess.WRITE)
        f.store_string("\n".join(cuts) + "\n")
        f.close()
    get_tree().quit()


## Films `shot` on `subject` (from _ready_for), returning the Unix times
## the take starts and ends, or [] if it didn't come off.
func _film(shot: Dictionary, subject: int) -> Array:
    _shot = shot
    _subject = subject
    _take_started = _now()
    _orbit_from = randf() * TAU
    _spectator.following = subject if shot.has("weapon") else -1
    _spectator.first_person = not shot.get("shoulder", false)
    var first := _spectator.following >= 0 and _spectator.first_person
    _hud.kill_feed_only = not first
    _hud.spectating = not first
    if shot.has("vehicle"):
        var v := _interp.sample_vehicle(subject)
        if not v.is_empty():
            _chase_dir = _nose(v)
    var s := _interp.sample(subject) if shot.has("weapon") else {}
    if not s.is_empty():
        _follow_aim = Vector2(s.yaw, s.pitch)
    await _wait(SETTLE)
    var from := _now()
    await _wait(shot.seconds)
    var to := _now()
    var kept := _came_off(shot, subject, from, to)
    return [from, to] if kept else []


## What `shot` would film now: a player or vehicle ID, 0 for a wide shot, or
## -1 if nothing's ready.
func _ready_for(shot: Dictionary) -> int:
    if shot.has("weapon"):
        var weapon := P.weapon_id(shot.weapon)
        var best := -1
        var latest := _now() - READY
        for e in _latest_entities:
            if e.alive and e.vehicle < 0 and e.weapon == weapon and _is_bot(e.player_id):
                var when := _when(e.player_id, weapon)
                if when > latest:
                    best = e.player_id
                    latest = when
        return best
    if shot.has("vehicle"):
        var kind := P.vehicle_kind(shot.vehicle)
        var vehicles := _interp.latest_vehicles()
        for id in vehicles:
            if vehicles[id].kind == kind and _driver(id) >= 0 and _going(id, kind):
                var ago := _now() - _when(_driver(id), shot.vehicle)
                if kind != P.VEHICLE_TANK or (ago > TANK_READY.x and ago < TANK_READY.y):
                    return id
        return -1
    return 0


## True if the take of `shot` on `subject` from `from` to `to` (Unix times)
## showed what it was for.
func _came_off(shot: Dictionary, subject: int, from: float, to: float) -> bool:
    # Anything in the last moment of a take is gone before it registers.
    to -= 0.2
    if shot.has("weapon"):
        var weapon := P.weapon_id(shot.weapon)
        var when := _when(subject, weapon) if weapon == P.WEAPON_ROCKET else _when(subject, "%d hit" % weapon)
        return when >= from and when <= to
    if shot.has("vehicle"):
        var kind := P.vehicle_kind(shot.vehicle)
        var driver := _driver(subject)
        if driver < 0 or not _going(subject, kind):
            return false
        var when := _when(driver, shot.vehicle)
        return kind != P.VEHICLE_TANK or (when >= from and when <= to)
    return true


## True if vehicle `id`, of `kind`, is going the way its shot wants: a car
## driving, a plane flying, a tank anyhow.
func _going(id: int, kind: int) -> bool:
    var v := _interp.sample_vehicle(id)
    if v.is_empty():
        return false
    match kind:
        P.VEHICLE_CAR:
            return v.vel.length() > CAR_SPEED
        P.VEHICLE_PLANE:
            return v.vel.length() > PLANE_SPEED and Net.map.raycast(v.pos, Vector3.DOWN, PLANE_HEIGHT) >= PLANE_HEIGHT
    return true


## The player driving vehicle `id`, or -1.
func _driver(id: int) -> int:
    for e in _latest_entities:
        if e.vehicle == id and e.seat == 0:
            return e.player_id
    return -1


## Notes that `shooter` fired `weapon`, from their vehicle's gun if they're
## in one.
func _fired(shooter: int, weapon: int) -> void:
    for e in _latest_entities:
        if e.player_id == shooter and e.vehicle >= 0:
            var v = _interp.latest_vehicles().get(e.vehicle)
            if v != null:
                _mark(shooter, P.VEHICLES[v.kind].name)
            return
    _mark(shooter, weapon)


func _mark(id: int, what) -> void:
    if not _did.has(id):
        _did[id] = {}
    _did[id][what] = _now()


## When player `id` last did `what` (see _did), or 0.
func _when(id: int, what) -> float:
    return _did.get(id, {}).get(what, 0.0)


# Shots. The spectator camera follows a player for the weapon shots; the
# others place it themselves, over where the spectator put it.

## Through the eyes of the player being filmed, or over their shoulder,
## where the spectator camera puts it, but looking along _follow_aim.
## Through their eyes, the HUD shows their health and weapons, and their
## crosshair and scope.
func _eyes(delta: float) -> void:
    var s := _interp.sample(_subject)
    if s.is_empty():
        return
    var turn := 1.0 - exp(-AIM_EASE * delta)
    _follow_aim = Vector2(lerp_angle(_follow_aim.x, s.yaw, turn), lerpf(_follow_aim.y, s.pitch, turn))
    var view := Basis.from_euler(Vector3(_follow_aim.y, _follow_aim.x, 0.0))
    var eye: Vector3 = s.pos + Vector3.UP * Movement.eye_height(s.crouched)
    if not _spectator.first_person:
        # As spectator.gd's over the shoulder, from _follow_aim.
        var back := (view * Vector3.BACK + Vector3.UP * (Spectator.FOLLOW_UP / Spectator.FOLLOW_BACK)).normalized()
        var reach := Spectator.FOLLOW_BACK * Vector2(1.0, Spectator.FOLLOW_UP / Spectator.FOLLOW_BACK).length()
        _camera.first_person(eye + back * maxf(Net.map.raycast(eye, back, reach) - 0.3, 0.5), _follow_aim.x, _follow_aim.y)
        return
    _camera.rotation = Vector3(_follow_aim.y, _follow_aim.x, 0.0)
    for e in _latest_entities:
        if e.player_id == _subject:
            _hud.set_health(e.health, e.alive)
            _hud.set_weapons(e)
    _hud.show_crosshair(_camera.aiming() < 0.5)
    _hud.show_scope(_camera.scope())


## Behind the vehicle being filmed and above, looking past it the way its
## nose points, or a tank's turret.
func _chase(delta: float) -> void:
    var v := _interp.sample_vehicle(_subject)
    if v.is_empty():
        return
    var nose := _nose(v)
    if v.kind != P.VEHICLE_PLANE:
        nose.y = 0.0
    # Not slerp: a rotation that's only near unit length gives it an axis
    # that isn't, and Godot complains every frame.
    _chase_dir = _chase_dir.lerp(nose.normalized(), 1.0 - exp(-3.0 * delta)).normalized()
    var c: Array = CHASE[v.kind]
    var flat := Vector3(_chase_dir.x, 0, _chase_dir.z).normalized()
    var right := flat.cross(Vector3.UP)
    var anchor: Vector3 = v.pos + Vector3.UP * 1.5
    var pos := _clear_of_walls(anchor, v.pos - _chase_dir * c[0] + Vector3.UP * c[1] + right * c[2])
    _look(pos, v.pos + _chase_dir * c[3], 70.0)


## The way vehicle `v` (as interpolation samples it) points, or its turret.
func _nose(v: Dictionary) -> Vector3:
    var turn: float = v.aim.x if v.kind == P.VEHICLE_TANK else 0.0
    return v.rot * (Basis(Vector3.UP, turn) * Vector3.FORWARD)


## Circling the middle of the map.
func _wide() -> void:
    var b: Vector4 = Net.map.bounds
    var centre := Vector3((b.x + b.z) / 2, 0, (b.y + b.w) / 2)
    var half := Vector2(b.z - b.x, b.w - b.y) / 2
    # Linear, not eased: the take is cut from the middle of the move.
    var t := clampf((_now() - _take_started) / (SETTLE + _shot.seconds), 0.0, 1.0)
    var a: float = _orbit_from + _shot.sweep * t
    var out: float = _shot.out
    var up: float = (maxf(half.x, half.y) * _shot.high + 4.0) * lerpf(1.1, 0.9, t)
    var pos := centre + Vector3(sin(a) * half.x * out, up, cos(a) * half.y * out)
    _look(pos, centre, 60.0)


func _look(pos: Vector3, at: Vector3, fov: float) -> void:
    _camera.position = pos
    var along := at - pos
    if along.length() > 0.01 and absf(along.normalized().y) < 0.99:
        _camera.look_at(at)
    _camera.fov = fov


## `want`, or the least height above it that sees `anchor` past the map's
## boxes, or failing that, pulled in toward `anchor` in front of them.
func _clear_of_walls(anchor: Vector3, want: Vector3) -> Vector3:
    for rise in CLIMBS:
        if _sees(anchor, want + Vector3.UP * rise):
            return want + Vector3.UP * rise
    want += Vector3.UP * CLIMBS[-1]
    var d := want - anchor
    var room: float = Net.map.raycast(anchor, d.normalized(), d.length())
    return anchor + d.normalized() * maxf(room - 0.4, 0.5)


## True if a camera at `spot` sees `from` with nothing in the way.
func _sees(from: Vector3, spot: Vector3) -> bool:
    var d := spot - from
    return Net.map.raycast(from, d.normalized(), d.length()) >= d.length() - 0.05


## The debug text never shows, whatever the settings say.
func _show_stats() -> void:
    pass


func _is_bot(id: int) -> bool:
    return _names.get(id, "").to_lower().ends_with(P.BOT_SUFFIX)


func _bots() -> int:
    return _names.keys().filter(_is_bot).size()


func _now() -> float:
    return Time.get_unix_time_from_system()


func _wait(seconds: float) -> void:
    await get_tree().create_timer(seconds).timeout


## Waits until `done` returns true, or fails naming `what` and returns false.
func _until(done: Callable, what: String) -> bool:
    var give_up := _now() + TIMEOUT
    while not done.call():
        if _now() > give_up:
            _fail("gave up waiting for " + what)
            return false
        await get_tree().process_frame
    return true


func _fail(why: String) -> void:
    push_error("demo: " + why)
    if _ffmpeg >= 0:
        OS.execute("kill", ["-INT", str(_ffmpeg)])
    get_tree().quit(1)
