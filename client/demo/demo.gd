extends "res://game/main.gd"
## The scripted demo behind `just demo`, on maps/demo.map: one take, with AI
## bots fighting all through it. This window is p0, an ordinary client
## shut in the map's sealed bunker, where nobody can see or shoot it. The
## camera isn't p0's eye: the script flies it freely each frame. Two actors
## (demo/actor.gd) on their own connections from this process do the
## stunts. Needs a server with `--map maps/demo.map --lobby 0`, joined by
## nobody else, and the path to lansgibbing-bot, which the demo starts once
## its actors are in their cars.
##
##   godot --path client --scene res://demo/demo.tscn -- --connect 127.0.0.1:7788 --bots PATH [--record DIR]
##
## With --record, ffmpeg records the take from the X display (the window
## at 0,0) to DIR/clip1.mkv. It starts with about RECORD_LEAD seconds of
## black. The demo quits at the end of the take.
##
## Everyone has a pistol, and a few bots pick up a rifle or a sniper. The
## one rocket launcher is up on the nest at the north end of the stunt
## lane, where Boomer spawns and no bot can climb.
##
## Before the take, behind a black screen, Maverick gets into car A at the
## south end of the stunt lane, and Boomer takes the rocket launcher. Then:
## 1. A crane shot over the arena while the bots fight, then down to follow
##    whoever's fighting hardest.
## 2. Maverick jumps car A off the kicker, over car B and onto the landing
##    ramp. Boomer, hidden on the nest till then, steps to its window and
##    blows car A up as it lands.
## 3. Boomer hops down, gets into car C and runs bots over, until three
##    are dead, time's up, or it's shot to pieces.
## 4. The camera cranes up and away over the arena.
##
## With bots about, things go wrong: Boomer can be shot on the way down, or
## car C wrecked. The take still ends well, skipping to the crane.

const Actor := preload("res://demo/actor.gd")

## Marks on maps/demo.map. p0 spawns in the bunker at BUNKER.
const BUNKER := Vector3(36.2, 0, -36.2)
## Beside car A's driver's door, which faces west.
const CAR_A_DOOR := Vector3(-33.7, 0, 36)
## Boomer takes the rocket launcher and waits behind the parapet beside the
## window, out of sight, and afterwards gets into car C by its west side.
const ROCKET_PAD := Vector3(-35, 2.6, -37.5)
const BESIDE_WINDOW := Vector3(-34.5, 2.6, -33.8)
const CAR_C_DOOR := Vector3(-27.7, 0, -30)
## The nest's window, which looks down the lane, and where Boomer lands
## hopping out of it.
const WINDOW := Vector3(-32, 2.6, -33.7)
const BELOW_WINDOW := Vector3(-32, 0, -31.5)
## Boomer goes to the window once car A is past the kicker's lip (z).
const KICKER_Z := -5.0
## The middle of the arena, for wide shots.
const ARENA := Vector3(6, 0, 0)
## East of the lane, low, for the jump and the blast that ends it.
const JUMP_CAMERA := Vector3(-18, 1.5, -12)
const BOTS := 8
const ROADKILLS := 3

## The camera eases toward each shot's position, and its aim toward the
## shot's target: the fraction of the way left after a second is
## exp(-gain). Moves longer than ARC_FROM metres rise ARC metres for each
## metre over, so a long move cranes up and over rather than through walls.
const ARC_FROM := 8.0
const ARC := 0.35
const FADE_SECONDS := 0.4
const FADE_OUT_SECONDS := 1.2
## x11grab takes a moment to start, so the take starts recording this long
## before it fades in.
const RECORD_LEAD := 1.0
## Any setup wait that takes longer than this has gone wrong.
const TIMEOUT := 40.0
## Things that happened, for finding the fight: how long they count for (s)
## and how near a player they count toward them (m).
const HEAT_SECONDS := 3.0
const HEAT_RADIUS := 8.0
## Swings round from over the shoulder (radians) the fight shot tries, in
## turn, when a wall's in the way.
const ORBITS := [0.0, -0.8, 0.8, -1.6, 1.6, -2.4, 2.4, PI]
## Heights (m) a shot rises through to see over a wall before it pulls in.
const CLIMBS := [0.0, 1.5, 3.0, 4.5, 6.0]

## What the camera is filming: a function returning [position, target,
## field of view]. While it's empty the camera stays put.
var _shot := Callable()
var _shot_started := 0.0
var _gain := 2.0
var _look_gain := 4.0
var _cam_pos := Vector3.ZERO
var _cam_look := Vector3.ZERO
var _fov := 60.0
## The next frame jumps straight to the shot instead of easing there.
var _cut := true
## Shots fired, blasts and deaths: [time, position, weight].
var _events: Array = []
## Each player's position at the last snapshot with them in, as [tick,
## position], and their velocity from the two before.
var _last_seen := {}
var _velocities := {}
## The bot the fight shot follows, and since when.
var _subject := -1
var _subject_since := 0.0
var _follow_yaw := 0.0
## How far round from over their right shoulder the fight shot has swung,
## to see past walls.
var _orbit := 0.0
## The way the chase shot looks along, eased from car C's heading.
var _chase_dir := Vector3.FORWARD
var _car_a := -1
var _car_c := -1
var _maverick: Actor
var _boomer: Actor
## Boomer's roadkills.
var _roadkills := 0
## The car hunting bots backs up until this time, after being stuck since
## _stuck_since.
var _reversing_until := 0.0
var _stuck_since := -1.0
## The bot it's after.
var _prey_id := -1
## Where each vehicle that's blown up did, by ID.
var _blasts := {}
var _bots_pid := -1
var _record_dir := ""
var _ffmpeg := -1
var _curtain: ColorRect


func _ready() -> void:
    super()
    var args := OS.get_cmdline_user_args()
    var i := args.find("--record")
    if i >= 0 and i + 1 < args.size():
        _record_dir = args[i + 1]
    i = args.find("--bots")
    if i < 0 or i + 1 >= args.size():
        _fail("needs --bots PATH to lansgibbing-bot")
        return
    var bots := args[i + 1]
    _hud.kill_feed_only = true
    var layer := CanvasLayer.new()
    layer.layer = 10
    add_child(layer)
    _curtain = ColorRect.new()
    _curtain.color = Color.BLACK
    _curtain.set_anchors_preset(Control.PRESET_FULL_RECT)
    _curtain.mouse_filter = Control.MOUSE_FILTER_IGNORE
    layer.add_child(_curtain)
    Net.shot_fired.connect(func(_shooter: int, origin: Vector3, end: Vector3, _hit: int, _head: bool, _weapon: int, _vehicle: int) -> void:
        _note(origin, 1.0)
        _note(end, 0.5))
    Net.rocket_exploded.connect(func(_id: int, pos: Vector3, _hit: bool) -> void:
        _note(pos, 3.0)
        _shake_at(pos, 60.0, 20.0))
    Net.vehicle_destroyed.connect(func(id: int, pos: Vector3) -> void:
        print("vehicle %d blew up at %s" % [id, pos])
        _note(pos, 6.0)
        _shake_at(pos, 150.0, 30.0)
        _blasts[id] = pos)
    Net.killed.connect(_on_kill)
    Net.snapshot_received.connect(_track)
    _direct(bots)


func _process(delta: float) -> void:
    super(delta)
    if not _has_snapshot or not _shot.is_valid():
        return
    var want: Array = _shot.call()
    var pos: Vector3 = want[0]
    if _cut:
        _cam_pos = pos
        _cam_look = want[1]
        _fov = want[2]
        _cut = false
    var far := _cam_pos.distance_to(pos)
    pos.y += maxf(far - ARC_FROM, 0.0) * ARC
    _cam_pos = _cam_pos.lerp(pos, 1.0 - exp(-_gain * delta))
    _cam_pos.y = maxf(_cam_pos.y, 0.4)
    _cam_look = _cam_look.lerp(want[1], 1.0 - exp(-_look_gain * delta))
    _fov = lerpf(_fov, want[2], 1.0 - exp(-3.0 * delta))
    _camera.position = _cam_pos
    var along := _cam_look - _cam_pos
    if along.length() > 0.01 and absf(along.normalized().y) < 0.99:
        _camera.look_at(_cam_look)
    # This hides p0's gun and shakes the view for blasts nearby.
    _camera.update(delta, P.WEAPON_NONE, false)
    _camera.fov = _fov


func _direct(bots: String) -> void:
    await _until(func() -> bool: return _has_snapshot, "p0 to join")
    if _prediction.state.pos.distance_to(BUNKER) > 0.01:
        _fail("p0 spawned at %s, not in the bunker; was someone else on the server?" % _prediction.state.pos)
    # Joining after p0, each spawns as far as can be from everyone in, so
    # Maverick beside car A and Boomer on the nest.
    _maverick = _actor("Maverick", 0x3a78d8)
    await _until(_maverick.joined, "Maverick to join")
    _boomer = _actor("Boomer", 0xd8643a)
    await _until(_boomer.joined, "Boomer to join")
    _car_a = _vehicle_near(CAR_A_DOOR)
    _car_c = _vehicle_near(CAR_C_DOOR)
    await _all([_board.bind(_maverick, [CAR_A_DOOR], -PI / 2), _arm_boomer])

    _bots_pid = OS.create_process(bots, ["--count", str(BOTS), _menu.address()])
    if _bots_pid < 0:
        _fail("couldn't start " + bots)
    await _until(func() -> bool: return _bot_ids().size() >= BOTS, "the bots to join")
    # Long enough for them to spread out and find each other.
    await _wait(6.0)

    # 1. Over the arena, then into the fight.
    _film(_crane.bind(ARENA, 38.0, 24.0, 20.0, 9.0, 0.6, -0.7, 9.0), 1.5, 2.0)
    await _start_take()
    await _wait(7.5)
    _film(_follow_fight, 1.2, 2.5)
    await _wait(11.0)

    # 2. The jump, watched from east of the lane. The camera zooms in on car
    # A far down it, and out as it comes past. Boomer goes to the window as
    # it takes the kicker, and fires once it's landed and coming straight
    # at them.
    _film(_jump_shot, 1.0, 3.0)
    await _wait(3.0)
    _maverick.drive = Vector2(0, 1)
    var started := _now()
    var at_window := false
    while not _blasts.has(_car_a) and _now() - started < 10.0 and _boomer.me.alive:
        if not at_window and _maverick.vehicle().get("pos", Vector3.ZERO).z < KICKER_Z:
            at_window = true
            _boomer.walk_to(WINDOW)
        if at_window and _boomer.me.pos.distance_to(WINDOW) < 0.1:
            _take_aim()
        await get_tree().physics_frame
    _maverick.drive = Vector2.ZERO
    if not _blasts.has(_car_a):
        push_warning("demo: car A didn't blow up")
    # Over the window's sill and down, and into car C, while the camera
    # watches the wreck burn.
    await _wait(0.4)
    _boomer.pitch = 0.0
    _boomer.walk_to(BELOW_WINDOW)
    _boomer.press(P.BTN_JUMP)
    await _wait(1.6)
    _boomer.walk_to(CAR_C_DOOR)
    started = _now()
    while _boomer.me.alive and _boomer.me.vehicle < 0 and _now() - started < 4.0:
        if _boomer.me.pos.distance_to(CAR_C_DOOR) < 0.1:
            _boomer.press(P.BTN_INTERACT)
        await get_tree().physics_frame

    # 3. Boomer in car C, running bots over, chased from behind.
    var end := _drawn_vehicle(_car_a)
    if _boomer.me.alive and _boomer.me.vehicle == _car_c:
        _stuck_since = -1.0
        _chase_dir = Vector3.BACK  # car C faces south
        _film(_chase_shot, 1.5, 4.0)
        started = _now()
        while _now() - started < 16.0 and (_roadkills < ROADKILLS or _now() - started < 6.0):
            if _boomer.vehicle().is_empty():
                break
            _hunt(_boomer, _prey(_boomer), 14.0)
            await get_tree().physics_frame
        _boomer.drive = Vector2.ZERO
        end = _blasts.get(_car_c, _drawn_vehicle(_car_c))
        if _blasts.has(_car_c):
            # Watch it burn a moment.
            _film(func(): return [_cam_pos, end, 60.0], 2.0, 6.0)
            await _wait(1.5)
    else:
        push_warning("demo: Boomer didn't get back into car C")

    # 4. Up and away.
    _film(_crane.bind(end, 12.0, 34.0, 4.0, 26.0, _yaw_from(end, _cam_pos), 0.8, 7.0), 0.8, 1.5)
    await _wait(5.0)
    await _end_take()
    _stop_bots()
    get_tree().quit()


func _actor(player_name: String, colour: int) -> Actor:
    var a := Actor.new()
    add_child(a)
    var parts := _menu.address().rsplit(":", true, 1)
    a.join(parts[0], int(parts[1]), player_name, colour)
    return a


## Walks `a` along `path` to beside a vehicle's door, turns them to `face`
## it, and gets them in.
func _board(a: Actor, path: Array, face: float) -> void:
    await a.walk_path(path)
    await a.turn_to(face, 0.2)
    await _press_until(a, func() -> bool: return a.me.vehicle >= 0, "%s in a car" % a.name)


## Walks Boomer to the rocket launcher, picks it up, and goes beside the
## window.
func _arm_boomer() -> void:
    await _boomer.walk_to(ROCKET_PAD)
    await _press_until(_boomer, func() -> bool: return _boomer.me.weapon == P.WEAPON_ROCKET, "the rocket launcher")
    await _boomer.walk_to(BESIDE_WINDOW)


## Presses interact for `a` until `done`, then lets go long enough that the
## next press counts as a new one.
func _press_until(a: Actor, done: Callable, what: String) -> void:
    a.press(P.BTN_INTERACT)
    await _until(done, what)
    for i in Actor.PRESS_TICKS + 2:
        await get_tree().physics_frame


## Steers `driver`'s car at `point` (null to roll to a stop), keeping to
## about `top_speed`, slowing for sharp turns and backing off anything it's
## stuck against. Call once a physics tick.
func _hunt(driver: Actor, point, top_speed: float) -> void:
    var v := driver.vehicle()
    if v.is_empty() or point == null:
        driver.drive = Vector2.ZERO
        return
    var rot: Quaternion = v.rot
    var to: Vector3 = point - v.pos
    var forward := rot * Vector3.FORWARD
    var angle := atan2(to.dot(rot * Vector3.RIGHT), to.dot(forward))
    var speed := driver.vehicle_vel.dot(forward)
    if _now() < _reversing_until:
        driver.drive = Vector2(-signf(angle), -1)
        return
    var want := lerpf(top_speed, 5.0, clampf(absf(angle) / (PI / 2), 0.0, 1.0))
    driver.drive = Vector2(clampf(angle * 2.0, -1.0, 1.0), clampf((want - speed) * 0.5, -1.0, 1.0))
    if absf(speed) < 1.0:
        if _stuck_since < 0.0:
            _stuck_since = _now()
        elif _now() - _stuck_since > 0.5:
            _reversing_until = _now() + 1.5
            _stuck_since = -1.0
    else:
        _stuck_since = -1.0


## Where the nearest bot on foot in front of `driver`'s car will be by the
## time it gets there, preferring ones it can see and the one it's after
## already; null for nobody.
func _prey(driver: Actor):
    var v := driver.vehicle()
    if v.is_empty():
        return null
    var rot: Quaternion = v.rot
    var forward := rot * Vector3.FORWARD
    var best = null
    var best_id := -1
    var best_cost := INF
    for e in _latest_entities:
        if not e.alive or e.vehicle >= 0 or not _is_bot(e.player_id):
            continue
        var to: Vector3 = e.pos - v.pos
        to.y = 0.0
        var d := to.length()
        # Turning round costs as much as driving 15 m, and a bot out of
        # sight as much as 40 m.
        var cost := d + (1.0 - forward.dot(to / maxf(d, 0.01))) * 7.5
        if not _clear(v.pos, e.pos + Vector3.UP * 0.75):
            cost += 40.0
        # Up on something, they're hard to drive at.
        if e.pos.y > 0.5:
            cost += 40.0
        if e.player_id == _prey_id:
            cost *= 0.6
        if cost < best_cost:
            best_cost = cost
            best_id = e.player_id
            var vel: Vector3 = _velocities.get(e.player_id, Vector3.ZERO)
            var lead := clampf(d / maxf(driver.vehicle_vel.length(), 8.0), 0.0, 1.2)
            best = e.pos + Vector3(vel.x, 0, vel.z) * lead
    _prey_id = best_id
    return best


## Boomer turns toward where car A will be when a rocket gets there, and
## fires once it's coming straight at them, in range, with nothing in the
## way.
func _take_aim() -> void:
    var v := _maverick.vehicle()
    if v.is_empty() or _boomer.me.weapon != P.WEAPON_ROCKET:
        return
    var eye: Vector3 = _boomer.me.pos + Vector3.UP * P.EYE_HEIGHT
    var vel := _maverick.vehicle_vel
    var to: Vector3 = v.pos - eye
    var aim: Vector3 = v.pos + vel * to.length() / (P.ROCKET_SPEED + vel.length())
    var at := aim - eye
    var yaw := atan2(-at.x, -at.z)
    _boomer.yaw = lerp_angle(_boomer.yaw, yaw, 0.35)
    _boomer.pitch = atan2(at.y, Vector2(at.x, at.z).length())
    var d := Vector2(to.x, to.z).length()
    var coming := vel.length() > 3.0 and vel.normalized().dot(-to.normalized()) > 0.9
    if d < 20.0 and d > 8.0 and coming and absf(angle_difference(_boomer.yaw, yaw)) < 0.03 and _clear(eye, aim):
        _boomer.press(P.BTN_FIRE)


## True if no map box is between `a` and `b`, or only one within half a
## metre of `b`.
func _clear(a: Vector3, b: Vector3) -> bool:
    var d := b - a
    return Net.map.raycast(a, d.normalized(), d.length()) >= d.length() - 0.5


func _track(tick: int, _ack: int, entities: Array, _vehicles: Array) -> void:
    for e in entities:
        var last = _last_seen.get(e.player_id)
        if last != null and tick > last[0]:
            var v: Vector3 = (e.pos - last[1]) / (tick - last[0]) * P.TICK_RATE
            # Faster than anyone walks is a respawn, or riding.
            _velocities[e.player_id] = v if v.length() < 2.0 * P.MOVE_SPEED else Vector3.ZERO
        _last_seen[e.player_id] = [tick, e.pos]


func _on_kill(killer: int, victim: int, cause: int) -> void:
    print("%s killed %s, cause %d" % [_names.get(killer, "?"), _names.get(victim, "?"), cause])
    if _boomer != null and killer == _boomer.net.player_id and cause == P.KILL_ROADKILL:
        _roadkills += 1
    var s := _interp.sample(victim)
    if not s.is_empty():
        _note(s.pos, 4.0)


# Shots. Each returns [camera position, what it looks at, field of view].

## Films `shot`, easing the camera there at `gain` and its aim at `look_gain`.
func _film(shot: Callable, gain: float, look_gain: float) -> void:
    _shot = shot
    _gain = gain
    _look_gain = look_gain
    _shot_started = _now()


## Circles `centre` over `seconds`, from `start` radians round (as yaw)
## through `sweep` more, moving from `r0` metres out and `h0` up to `r1`
## and `h1`, and looking at the fight nearest the middle.
func _crane(centre: Vector3, r0: float, r1: float, h0: float, h1: float, start: float, sweep: float, seconds: float) -> Array:
    var t := smoothstep(0.0, 1.0, clampf((_now() - _shot_started) / seconds, 0.0, 1.0))
    var a := start + sweep * t
    var pos := centre + Vector3(sin(a), 0, cos(a)) * lerpf(r0, r1, t) + Vector3.UP * lerpf(h0, h1, t)
    var hot = _hottest()
    var look := centre if hot == null else centre.lerp(_drawn_player(hot), 0.4)
    return [pos, look, 55.0]


## Over the shoulder of whichever bot is in the thick of it, sticking with
## them a few seconds before switching.
func _follow_fight() -> Array:
    var s := _interp.sample(_subject) if _subject >= 0 else {}
    var lost: bool = s.is_empty() or not s.alive or s.vehicle >= 0
    # Stay a moment on one that's just died, for the gibs.
    if _subject < 0 or (lost and _now() - _subject_since > 1.0) or _now() - _subject_since > 5.0:
        var hot = _hottest()
        if hot != null and hot != _subject:
            _subject = hot
            _subject_since = _now()
            s = _interp.sample(hot)
            _follow_yaw = s.yaw
            _orbit = 0.0
    if s.is_empty():
        return [_cam_pos, _cam_look, 60.0]
    var dt := get_process_delta_time()
    _follow_yaw = lerp_angle(_follow_yaw, s.yaw, 1.0 - exp(-1.5 * dt))
    var head: Vector3 = s.pos + Vector3.UP * 1.6
    # Swing round as little as will see them past any wall, keeping the
    # swing we have while it still does.
    var swing := _orbit
    if not _sees(head, _follow_spot(s.pos, _follow_yaw + _orbit)):
        for o in ORBITS:
            if _sees(head, _follow_spot(s.pos, _follow_yaw + o)):
                swing = o
                break
    _orbit = lerp_angle(_orbit, swing, 1.0 - exp(-2.0 * dt))
    var pos := _clear_of_walls(head, _follow_spot(s.pos, _follow_yaw + _orbit))
    var forward := Vector3(-sin(_follow_yaw), 0, -cos(_follow_yaw))
    return [pos, s.pos + forward * 6.0 + Vector3.UP, 60.0]


## Behind and to the right of someone at `pos` facing `yaw`, and above.
func _follow_spot(pos: Vector3, yaw: float) -> Vector3:
    var forward := Vector3(-sin(yaw), 0, -cos(yaw))
    var right := Vector3(cos(yaw), 0, -sin(yaw))
    return pos - forward * 5.5 + right * 2.0 + Vector3.UP * 2.8


## From east of the lane, following car A, zoomed so it stays about the same
## size on screen until it's close.
func _jump_shot() -> Array:
    var car := _drawn_vehicle(_car_a)
    var d := JUMP_CAMERA.distance_to(car)
    return [JUMP_CAMERA, car, clampf(rad_to_deg(2.0 * atan(6.0 / maxf(d, 0.1))), 20.0, 70.0)]


## Behind car C and above, looking past it the way it's going.
func _chase_shot() -> Array:
    var v := _interp.sample_vehicle(_car_c)
    if v.is_empty():
        return [_cam_pos, _cam_look, 60.0]
    var flat := Vector3(v.vel.x, 0, v.vel.z)
    if flat.length() > 2.0:
        _chase_dir = _chase_dir.slerp(flat.normalized(), 1.0 - exp(-2.0 * get_process_delta_time())).normalized()
    var anchor: Vector3 = v.pos + Vector3.UP * 1.5
    var pos := _clear_of_walls(anchor, v.pos - _chase_dir * 10.0 + Vector3.UP * 4.5)
    return [pos, v.pos + _chase_dir * 6.0, 60.0]


## True if a camera at `spot` sees `head` with nothing in the way.
func _sees(head: Vector3, spot: Vector3) -> bool:
    var d := spot - head
    return Net.map.raycast(head, d.normalized(), d.length()) >= d.length() - 0.05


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


## Remembers something happening at `pos`, worth `weight` toward finding
## the fight.
func _note(pos: Vector3, weight: float) -> void:
    _events.append([_now(), pos, weight])
    while not _events.is_empty() and _now() - _events[0][0] > HEAT_SECONDS:
        _events.pop_front()


## The living bot on foot with the most going on around them lately, or
## null if nothing is.
func _hottest():
    var best = null
    var best_heat := 0.0
    for e in _latest_entities:
        if not e.alive or e.vehicle >= 0 or not _is_bot(e.player_id):
            continue
        var heat := 0.0
        for ev in _events:
            if ev[1].distance_to(e.pos) < HEAT_RADIUS:
                heat += ev[2] * (1.0 - (_now() - ev[0]) / HEAT_SECONDS)
        if heat > best_heat:
            best_heat = heat
            best = e.player_id
    return best


## Shakes the view for a blast of `strength` at `pos`, fading to nothing
## `reach` metres away.
func _shake_at(pos: Vector3, strength: float, reach: float) -> void:
    var d := _camera.global_position.distance_to(pos)
    if d < reach:
        _camera.shake(roundi(strength * (1.0 - d / reach)))


func _is_bot(id: int) -> bool:
    return _names.get(id, "").to_lower().ends_with(P.BOT_SUFFIX)


func _bot_ids() -> Array:
    return _names.keys().filter(_is_bot)


## Where this client draws a player.
func _drawn_player(id: int) -> Vector3:
    var s := _interp.sample(id)
    return s.pos if not s.is_empty() else ARENA


## Where this client draws a vehicle, or where the camera's looking.
func _drawn_vehicle(id: int) -> Vector3:
    var v := _interp.sample_vehicle(id)
    return v.pos if not v.is_empty() else _cam_look


## The vehicle nearest `point` in the newest snapshot, or -1 for none.
func _vehicle_near(point: Vector3) -> int:
    var vehicles := _interp.latest_vehicles()
    var best := -1
    for id in vehicles:
        if best < 0 or vehicles[id].pos.distance_to(point) < vehicles[best].pos.distance_to(point):
            best = id
    return best


## The yaw of the direction from `centre` out to `pos`, as _crane takes it.
func _yaw_from(centre: Vector3, pos: Vector3) -> float:
    return atan2(pos.x - centre.x, pos.z - centre.z)


func _now() -> float:
    return Time.get_ticks_msec() / 1000.0


## Starts recording, if asked to, and fades in from black.
func _start_take() -> void:
    _cut = true
    if not _record_dir.is_empty():
        var size := DisplayServer.window_get_size()
        _ffmpeg = OS.create_process("ffmpeg", [
            "-loglevel", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", "30",
            "-video_size", "%dx%d" % [size.x, size.y], "-i", OS.get_environment("DISPLAY"),
            "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12",
            _record_dir.path_join("clip1.mkv")])
        if _ffmpeg < 0:
            _fail("couldn't start ffmpeg")
        await _wait(RECORD_LEAD)
    await create_tween().tween_property(_curtain, "color:a", 0.0, FADE_SECONDS).finished


## Fades to black and stops recording.
func _end_take() -> void:
    await create_tween().tween_property(_curtain, "color:a", 1.0, FADE_OUT_SECONDS).finished
    if _ffmpeg < 0:
        return
    await _wait(0.1)
    OS.execute("kill", ["-INT", str(_ffmpeg)])
    await _until(func() -> bool: return not OS.is_process_running(_ffmpeg), "ffmpeg to stop")
    print("recorded the take")
    _ffmpeg = -1


func _stop_bots() -> void:
    if _bots_pid >= 0:
        OS.kill(_bots_pid)
        _bots_pid = -1


func _wait(seconds: float) -> void:
    await get_tree().create_timer(seconds).timeout


## Waits until `done` returns true, checking every physics tick. `what` is
## what it's waiting for, should it give up.
func _until(done: Callable, what: String) -> void:
    var give_up := Time.get_ticks_msec() + TIMEOUT * 1000
    while not done.call():
        if Time.get_ticks_msec() > give_up:
            _fail("gave up waiting for " + what)
        await get_tree().physics_frame


## Runs coroutines side by side and waits for them all to finish.
func _all(jobs: Array[Callable]) -> void:
    var left := [jobs.size()]
    for job in jobs:
        _finish(job, left)
    await _until(func() -> bool: return left[0] == 0, "%d jobs" % jobs.size())


func _finish(job: Callable, left: Array) -> void:
    await job.call()
    left[0] -= 1


func _fail(why: String) -> void:
    push_error("demo: " + why)
    _stop_bots()
    if _ffmpeg >= 0:
        OS.execute("kill", ["-INT", str(_ffmpeg)])
    get_tree().quit(1)
