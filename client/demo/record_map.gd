extends "res://game/main.gd"
## `just record-map`: spectates a round and films it from a camera circling
## the whole map, following nobody, or with --pov through one bot's eyes at
## a time, moving to another living bot POV_DEAD_SECONDS after it dies.
## Needs a server whose lobby fills with AI bots once a spectator is
## watching (--lobby N).
##
##   godot --path client --scene res://demo/record_map.tscn -- --connect ADDR --spectate --name camera
##       --players N [--pov] [--record FILE]
##
## It waits for N bots, then fades in and films until the round ends, shows
## the winner and the scores for a few seconds and fades out. With --record,
## ffmpeg records the X display (the window at 0,0) to FILE, starting about
## RECORD_LEAD seconds before the fade in. It quits once done.

const FADE_SECONDS := 0.6
const FADE_OUT_SECONDS := 1.2
## x11grab takes a moment to start.
const RECORD_LEAD := 1.0
## Seconds on the winner and scores at the end.
const SCORES_SECONDS := 5.0
## Any wait for joining longer than this has gone wrong.
const TIMEOUT := 60.0
const FOV := 60.0
## The orbit, for a map whose longer half is `h` metres: a lap takes
## clamp(h * LAP_PER_METRE, LAP_MIN, LAP_MAX) seconds, at a height of
## h * HEIGHT_PER_METRE + HEIGHT_BASE. Twice a lap the camera swings in
## to NEAR and back out to NEAR + SWING times the map's half extents, where
## NEAR = clamp(NEAR_METRES / h, NEAR_MIN, 1): beyond the walls of a small
## map, well inside a big one.
const LAP_PER_METRE := 0.75
const LAP_MIN := 45.0
const LAP_MAX := 90.0
const HEIGHT_PER_METRE := 0.18
const HEIGHT_BASE := 12.0
const NEAR_METRES := 24.0
const NEAR_MIN := 0.45
const SWING := 0.4
## With --pov, how long the camera stays with a dead bot.
const POV_DEAD_SECONDS := 1.5

var _players := 0
var _pov := false
## With --pov, how long the bot we're riding with has been dead.
var _dead_for := 0.0
var _record := ""
var _ffmpeg := -1
## When the take started, which the orbit runs from.
var _started := -1.0
var _round_over := false
var _curtain: ColorRect


func _ready() -> void:
    super()
    var args := OS.get_cmdline_user_args()
    var i := args.find("--players")
    _players = int(args[i + 1]) if i >= 0 and i + 1 < args.size() else 0
    i = args.find("--record")
    _record = args[i + 1] if i >= 0 and i + 1 < args.size() else ""
    _pov = args.has("--pov")
    _hud.kill_feed_only = true
    var layer := CanvasLayer.new()
    layer.layer = 10
    add_child(layer)
    _curtain = ColorRect.new()
    _curtain.color = Color.BLACK
    _curtain.set_anchors_preset(Control.PRESET_FULL_RECT)
    _curtain.mouse_filter = Control.MOUSE_FILTER_IGNORE
    layer.add_child(_curtain)
    Net.match_state.connect(func(phase: int, _ends: int, _limit: int, winner: int, team: int) -> void:
        if phase == P.PHASE_INTERMISSION and _started >= 0.0 and not _round_over:
            var by: String = "the %s team" % P.TEAMS[team].name if team >= 0 else _names.get(winner, "nobody")
            print("round over, won by %s" % by)
            _round_over = true)
    Net.killed.connect(func(killer: int, victim: int, _cause: int) -> void:
        print("%s killed %s" % [_names.get(killer, "?"), _names.get(victim, "?")]))
    _direct()


func _process(delta: float) -> void:
    if _pov:
        _ride(delta)
    super(delta)
    _hud.set_watching("")
    if _pov or not _has_snapshot or Net.map == null:
        return
    var b: Vector4 = Net.map.bounds
    var centre := Vector3((b.x + b.z) / 2, 0, (b.y + b.w) / 2)
    var half := Vector2(b.z - b.x, b.w - b.y) / 2
    var h := maxf(half.x, half.y)
    var near := clampf(NEAR_METRES / h, NEAR_MIN, 1.0)
    var t := _now() - _started if _started >= 0.0 else 0.0
    var a := TAU * t / clampf(h * LAP_PER_METRE, LAP_MIN, LAP_MAX) + 0.6
    var r := lerpf(near, near + SWING, 0.5 + 0.5 * cos(2.0 * a))
    var height := (h * HEIGHT_PER_METRE + HEIGHT_BASE) * lerpf(0.85, 1.15, 0.5 + 0.5 * sin(1.3 * a))
    _camera.position = centre + Vector3(sin(a) * half.x * r, height, cos(a) * half.y * r)
    _camera.look_at(centre + Vector3.UP)
    _camera.fov = FOV


## Follows one bot through its eyes, and another living one once it has
## been dead for POV_DEAD_SECONDS, so the take stays on the fighting.
## main.gd's spectating places the camera.
func _ride(delta: float) -> void:
    if not _has_snapshot:
        return
    var s: Dictionary = _interp.sample(_spectator.following) if _spectator.following >= 0 else {}
    _dead_for = _dead_for + delta if s.is_empty() or not s.alive else 0.0
    if _spectator.following >= 0 and _dead_for < POV_DEAD_SECONDS:
        return
    var alive := _names.keys().filter(func(id: int) -> bool:
        var t: Dictionary = _interp.sample(id)
        return id != _spectator.following and not t.is_empty() and t.alive)
    if alive.is_empty():
        return
    _spectator.following = alive.pick_random()
    _spectator.first_person = true
    _dead_for = 0.0


func _direct() -> void:
    if not Net.spectating and not await _until(func() -> bool: return Net.spectating, "to join as a spectator"):
        return
    if not await _until(func() -> bool: return _bots() >= _players, "%d bots" % _players):
        return
    # A moment for them all to spawn.
    await _wait(1.0)
    _started = _now()
    if not _record.is_empty():
        var size := DisplayServer.window_get_size()
        _ffmpeg = OS.create_process("ffmpeg", [
            "-loglevel", "error", "-y", "-f", "x11grab", "-draw_mouse", "0", "-framerate", "30",
            "-video_size", "%dx%d" % [size.x, size.y], "-i", OS.get_environment("DISPLAY"),
            "-c:v", "libx264", "-preset", "ultrafast", "-crf", "12", _record])
        if _ffmpeg < 0:
            _fail("couldn't start ffmpeg")
            return
        await _wait(RECORD_LEAD)
    await create_tween().tween_property(_curtain, "color:a", 0.0, FADE_SECONDS).finished
    while not _round_over:
        await get_tree().process_frame
    # The winner and scores, over the camera still going round.
    await _wait(1.0)
    _hud.kill_feed_only = false
    await _wait(SCORES_SECONDS)
    await create_tween().tween_property(_curtain, "color:a", 1.0, FADE_OUT_SECONDS).finished
    if _ffmpeg >= 0:
        await _wait(0.1)
        OS.execute("kill", ["-INT", str(_ffmpeg)])
        while OS.is_process_running(_ffmpeg):
            await get_tree().process_frame
        print("recorded the take")
    get_tree().quit()


## The debug text never shows, whatever the settings say.
func _show_stats() -> void:
    pass


func _bots() -> int:
    return _names.values().filter(func(n: String) -> bool: return n.to_lower().ends_with(P.BOT_SUFFIX)).size()


func _now() -> float:
    return Time.get_ticks_msec() / 1000.0


func _wait(seconds: float) -> void:
    await get_tree().create_timer(seconds).timeout


## Waits until `done` returns true, or fails naming `what` and returns false.
func _until(done: Callable, what: String) -> bool:
    var give_up := Time.get_ticks_msec() + TIMEOUT * 1000
    while not done.call():
        if Time.get_ticks_msec() > give_up:
            _fail("gave up waiting for " + what)
            return false
        await get_tree().process_frame
    return true


func _fail(why: String) -> void:
    push_error("record-map: " + why)
    if _ffmpeg >= 0:
        OS.execute("kill", ["-INT", str(_ffmpeg)])
    get_tree().quit(1)
