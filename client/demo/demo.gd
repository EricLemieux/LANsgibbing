extends "res://game/main.gd"
## The scripted demo behind `just demo`, on maps/demo.map. This window is the
## camera, p0: an ordinary client whose aim the script turns, smoothly, at
## whatever it's watching, and which fires its own sniper rifle. p1 and p2
## are actors (demo/actor.gd) on their own connections from this process.
## Every clip is set up off camera, between fades to black, so players walk
## to their marks unseen. Needs a server with `--map maps/demo.map
## --weapons sniper,rocket`, joined by nobody else.
##
##   godot --path client --scene res://demo/demo.tscn -- --connect 127.0.0.1:7788 [--record DIR]
##
## With --record, ffmpeg records each clip from the X display (the window
## at 0,0) to DIR/clipN.mkv. Each starts with about RECORD_LEAD seconds of
## black. The demo quits after the last clip.
##
## 1. p1 walks to a car and gets in.
## 2. p1 drives it off the ramp and lands on p2.
## 3. p2, back with a rocket launcher, blows up p1 as they drive at them in
##    the other car, turns round to face p0, and p0 shoots them in the head.

const Actor := preload("res://demo/actor.gd")

## Marks on maps/demo.map, and where p0 stands for each clip. p0 spawns at
## CAMERA_1.
const CAMERA_1 := Vector3(-8, 0, 14)
## West of the ramp and the landing, a little south.
const CAMERA_2 := Vector3(-14, 0, -3)
## Behind p2's left shoulder as they face car B.
const CAMERA_3 := Vector3(-8, 0, 19)
## p1 gets to the start of their walk to car A by way of the first point,
## which keeps them off the ramp.
const P1_PATH := [Vector3(-7, 0, 0), Vector3(-12, 0, 23)]
## Beside car A's driver's door, which faces west, toward CAMERA_1.
const CAR_A_DOOR := Vector3(-2.2, 0, 22)
## Where car A comes down off the ramp.
const LANDING := Vector3(0, 0, -3.5)
## Beside car B's driver's door, which faces south. A straight walk from car
## A misses the ramp and the crates.
const CAR_B_PATH := [Vector3(26, 0, 18.2)]
const ROCKET_PAD := Vector3(-3, 0, 13)
const P2_ROCKET_MARK := Vector3(0, 0, 16)
## p2 fires once car B's centre is this close (m), aimed at it. The car
## comes straight down the line of fire, so the rocket meets it.
const FIRE_RANGE := 16.0

## How fast the camera turns toward what it watches: the fraction of the
## way left after one second is exp(-CAMERA_GAIN).
const CAMERA_GAIN := 6.0
## Narrower than the game's 75 degrees, so the players read bigger.
const CAMERA_FOV := 60.0
## The camera watches this far ahead of a moving car, in seconds.
const CAMERA_LEAD := 0.3
const FADE_SECONDS := 0.4
## x11grab takes a moment to start, so a clip starts recording this long
## before it fades in.
const RECORD_LEAD := 1.0
## Any wait that takes longer than this has gone wrong.
const TIMEOUT := 40.0

## What the camera turns toward: a function returning a world point. While
## it's empty the camera stays put.
var _watch := Callable()
var _blast = null  # where the last vehicle blew up
var _record_dir := ""
var _clips := 0
var _ffmpeg := -1
var _curtain: ColorRect


func _ready() -> void:
    super()
    var args := OS.get_cmdline_user_args()
    var i := args.find("--record")
    if i >= 0 and i + 1 < args.size():
        _record_dir = args[i + 1]
    _hud.show_stats = false
    _camera.base_fov = CAMERA_FOV
    _camera.fov = CAMERA_FOV
    var layer := CanvasLayer.new()
    layer.layer = 10
    add_child(layer)
    _curtain = ColorRect.new()
    _curtain.color = Color.BLACK
    _curtain.set_anchors_preset(Control.PRESET_FULL_RECT)
    _curtain.mouse_filter = Control.MOUSE_FILTER_IGNORE
    layer.add_child(_curtain)
    Net.vehicle_destroyed.connect(func(id: int, pos: Vector3) -> void:
        print("vehicle %d blew up at %s" % [id, pos])
        _blast = pos)
    Net.rocket_exploded.connect(func(id: int, pos: Vector3, _hit: bool) -> void:
        print("rocket %d blew up at %s" % [id, pos]))
    Net.killed.connect(func(killer: int, victim: int, cause: int) -> void:
        print("player %d killed player %d, cause %d" % [killer, victim, cause]))
    _direct()


func _process(delta: float) -> void:
    var point = _watch.call() if _watch.is_valid() else null
    if point != null and _has_snapshot:
        var d: Vector3 = point - _eye()
        var k := 1.0 - exp(-CAMERA_GAIN * delta)
        _yaw = lerp_angle(_yaw, atan2(-d.x, -d.z), k)
        _pitch = lerpf(_pitch, atan2(d.y, Vector2(d.x, d.z).length()), k)
    super(delta)


func _direct() -> void:
    await _until(func() -> bool: return _has_snapshot, "p0 to join")
    # Joining after p0, they spawn away from the camera.
    var p1 := _actor("p1", 0x3a78d8)
    await _until(p1.joined, "p1 to join")
    var p2 := _actor("p2", 0xd8643a)
    await _until(p2.joined, "p2 to join")
    if _prediction.state.pos.distance_to(CAMERA_1) > 0.01:
        _fail("p0 spawned at %s, not CAMERA_1; was someone else on the server?" % _prediction.state.pos)

    # 1. Into the car, watching p1 and the car.
    await _all([p1.walk_path.bind(P1_PATH), p2.walk_to.bind(LANDING)])
    p1.yaw = Actor.yaw_towards(P1_PATH[-1], CAR_A_DOOR)
    p2.yaw = PI  # watching the ramp
    var car_a := _vehicle_near(CAR_A_DOOR)
    _watch = func(): return _drawn(p1).lerp(_drawn_vehicle(car_a), 0.5) + Vector3.UP
    await _start_clip()
    await _wait(0.6)
    await p1.walk_to(CAR_A_DOOR)
    await p1.turn_to(-PI / 2, 0.25)
    p1.press(P.BTN_INTERACT)
    await _until(func() -> bool: return p1.me.vehicle == car_a, "p1 in car A")
    await _wait(1.2)
    await _end_clip()

    # 2. Off the ramp and onto p2, watching both.
    _watch = Callable()
    await _walk_camera(CAMERA_2)
    _watch = func(): return _drawn_vehicle(car_a).lerp(LANDING + Vector3.UP, 0.6)
    await _start_clip()
    await _wait(0.6)
    p1.drive = Vector2(0, 1)
    await _until(func() -> bool: return not p2.me.alive, "roadkill")
    await _wait(0.25)
    p1.drive = Vector2(0, -1)
    await _until(func() -> bool: return _car_speed(car_a) < 0.5, "car A to stop")
    p1.drive = Vector2.ZERO
    await _wait(1.0)
    await _end_clip()

    # 3. Rocket, then sniper. Waiting for p2 to respawn first, with everyone
    # where they are now, puts them in a southern corner, with a clear walk
    # to the rocket launcher.
    await _until(func() -> bool: return p2.me.alive, "p2 to respawn")
    p1.press(P.BTN_INTERACT)
    await _until(func() -> bool: return p1.me.vehicle < 0, "p1 out of car A")
    _watch = Callable()
    await _all([_walk_camera.bind(CAMERA_3), _board.bind(p1, CAR_B_PATH, 0.0), _fetch_rocket.bind(p2)])
    var car_b: int = p1.me.vehicle
    p2.yaw = -PI / 2  # at car B
    _watch = func(): return _drawn(p2).lerp(_drawn_vehicle(car_b), 0.6) + Vector3.UP
    await _start_clip()
    await _wait(0.8)
    p1.drive = Vector2(0, 1)
    await _until(func() -> bool: return p1.vehicle().pos.distance_to(p2.me.pos) <= FIRE_RANGE, "car B in range")
    p2.aim_at(p1.vehicle().pos)
    p2.press(P.BTN_FIRE)
    await _until(func() -> bool: return _blast != null, "car B to blow up")
    var blast: Vector3 = _blast
    _watch = func(): return blast
    await _wait(1.0)
    p2.turn_to(Actor.yaw_towards(p2.me.pos, CAMERA_3), 0.7)
    var head: Vector3 = p2.me.pos + Vector3.UP * (P.PLAYER_HEIGHT - P.HEAD_RADIUS)
    _watch = func(): return head
    await _wait(1.2)
    await _fire_at(head)
    await _until(func() -> bool: return not p2.me.alive, "sniper kill")
    await _wait(1.5)
    await _end_clip()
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
    a.press(P.BTN_INTERACT)
    await _until(func() -> bool: return a.me.vehicle >= 0, "%s in a car" % a.name)


## Walks `a` to the rocket launcher, picks it up, and goes to their mark.
func _fetch_rocket(a: Actor) -> void:
    await a.walk_to(ROCKET_PAD)
    a.press(P.BTN_INTERACT)
    await _until(func() -> bool: return a.me.weapon == P.WEAPON_ROCKET, "rocket pickup")
    await a.walk_to(P2_ROCKET_MARK)


## Walks the camera straight to `to`, holding forward and facing it. Good to
## about a stride, which is all the camera needs.
func _walk_camera(to: Vector3) -> void:
    await _until(func() -> bool:
        var d: Vector3 = to - _prediction.state.pos
        d.y = 0.0
        if d.length() < P.MOVE_SPEED / P.TICK_RATE:
            return true
        _yaw = atan2(-d.x, -d.z)
        Input.action_press("move_forward")
        return false, "p0 to walk to %s" % to)
    Input.action_release("move_forward")


## Turns the camera onto `point`, then fires one shot exactly at it.
func _fire_at(point: Vector3) -> void:
    _watch = func(): return point
    var d := point - _eye()
    var yaw := atan2(-d.x, -d.z)
    var pitch := atan2(d.y, Vector2(d.x, d.z).length())
    await _until(func() -> bool: return absf(angle_difference(_yaw, yaw)) < 0.01 and absf(_pitch - pitch) < 0.01, "aim")
    _watch = Callable()
    _yaw = yaw
    _pitch = pitch
    # Held for a few inputs, as an actor presses (see Actor.PRESS_TICKS).
    Input.action_press("fire")
    for i in Actor.PRESS_TICKS:
        await get_tree().physics_frame
    Input.action_release("fire")


func _eye() -> Vector3:
    return _prediction.render_pos() + Vector3.UP * P.EYE_HEIGHT


## Where this client draws an actor, or where the server has them.
func _drawn(a: Actor) -> Vector3:
    var s := _interp.sample(a.net.player_id)
    return s.pos if not s.is_empty() else a.me.pos


## Where this client draws a vehicle, a little ahead if it's moving.
func _drawn_vehicle(id: int) -> Vector3:
    var v := _interp.sample_vehicle(id)
    return v.pos + v.vel * CAMERA_LEAD if not v.is_empty() else _eye()


## The vehicle nearest `point` in the newest snapshot, or -1 for none.
func _vehicle_near(point: Vector3) -> int:
    var vehicles := _interp.latest_vehicles()
    var best := -1
    for id in vehicles:
        if best < 0 or vehicles[id].pos.distance_to(point) < vehicles[best].pos.distance_to(point):
            best = id
    return best


func _car_speed(id: int) -> float:
    var v := _interp.sample_vehicle(id)
    return v.vel.length() if not v.is_empty() else 0.0


## Starts recording, if asked to, and fades in from black.
func _start_clip() -> void:
    if not _record_dir.is_empty():
        _clips += 1
        var size := DisplayServer.window_get_size()
        _ffmpeg = OS.create_process("ffmpeg", [
            "-loglevel", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", "30",
            "-video_size", "%dx%d" % [size.x, size.y], "-i", OS.get_environment("DISPLAY"),
            "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12",
            _record_dir.path_join("clip%d.mkv" % _clips)])
        if _ffmpeg < 0:
            _fail("couldn't start ffmpeg")
        await _wait(RECORD_LEAD)
    await create_tween().tween_property(_curtain, "color:a", 0.0, FADE_SECONDS).finished


## Fades to black and stops recording.
func _end_clip() -> void:
    await create_tween().tween_property(_curtain, "color:a", 1.0, FADE_SECONDS).finished
    if _ffmpeg < 0:
        return
    await _wait(0.1)
    OS.execute("kill", ["-INT", str(_ffmpeg)])
    await _until(func() -> bool: return not OS.is_process_running(_ffmpeg), "ffmpeg to stop")
    print("recorded clip %d" % _clips)
    _ffmpeg = -1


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
    if _ffmpeg >= 0:
        OS.execute("kill", ["-INT", str(_ffmpeg)])
    get_tree().quit(1)
