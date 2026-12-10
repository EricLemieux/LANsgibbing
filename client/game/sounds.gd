extends Node3D
## Sound effects. Each one is an Ogg Vorbis file in res://sounds/ that
## tools/make_sounds.py synthesises (`just sounds`). They're read at run time
## with AudioStreamOggVorbis.load_from_file rather than imported, like the
## gun models, so a fresh clone needs no import step; their .import files say
## `importer="keep"`. A sound with takes is NAME_1.ogg, NAME_2.ogg and so on,
## and each play picks one at random.
##
## Sounds in the world play from where they happened, through the camera's
## ears. Past FAR_METRES, a sound with a NAME_far version plays that instead:
## the boom dulled, without the crack. Our own shots,
## steps and hurts, and the round's and objectives' news, play without a
## position. This node handles explosions, our death, objectives and the round
## itself; main.gd calls play(), play_at(), passed() and engine() for the
## rest, since only it knows which shots are ours, where feet fall and how
## fast vehicles go.

const P := preload("res://net/protocol.gd")
const PATH := "res://sounds/%s.ogg"
## Per sound: [volume in dB, unit size in metres (inside it a sound plays
## at full volume; at twice it, 6 dB down), pitch spread (each play is
## pitched up or down by up to this fraction)]. Every sound make_sounds.py
## writes needs a line. Volumes stay at 6 dB or under, the most Godot lets
## a sound in the world reach (its max_db).
const SOUNDS := {
	"pistol": [5.0, 15.0, 0.04],
	"pistol_far": [0.0, 80.0, 0.04],
	"rifle": [5.0, 15.0, 0.04],
	"rifle_far": [0.0, 80.0, 0.04],
	"sniper": [6.0, 25.0, 0.03],
	"sniper_far": [4.0, 120.0, 0.03],
	"shotgun": [6.0, 18.0, 0.04],
	"shotgun_far": [1.0, 80.0, 0.04],
	"rocket": [4.0, 15.0, 0.05],
	"rocket_far": [0.0, 80.0, 0.05],
	"explosion": [4.0, 30.0, 0.08],
	"explosion_far": [2.0, 150.0, 0.08],
	"explosion_big": [6.0, 40.0, 0.06],
	"flyby": [-4.0, 3.0, 0.1],
	"impact": [-8.0, 5.0, 0.1],
	"impact_body": [-6.0, 5.0, 0.1],
	"footstep": [-12.0, 6.0, 0.08],
	"land": [-9.0, 6.0, 0.05],
	"reload": [-8.0, 4.0, 0.03],
	"reload_done": [-8.0, 4.0, 0.03],
	"throw": [-6.0, 4.0, 0.05],
	"pickup": [-6.0, 0.0, 0.05],
	"hurt": [-4.0, 0.0, 0.08],
	"death": [-3.0, 0.0, 0.0],
	"heal": [-8.0, 0.0, 0.0],
	"beep": [-16.0, 0.0, 0.0],
	"go": [-12.0, 0.0, 0.0],
	"round_end": [-12.0, 0.0, 0.0],
	"score_good": [-12.0, 0.0, 0.0],
	"score_bad": [-12.0, 0.0, 0.0],
	"flag_taken": [-14.0, 0.0, 0.0],
	"flag_dropped": [-14.0, 0.0, 0.0],
	"flag_returned": [-14.0, 0.0, 0.0],
	"turkey": [-4.0, 0.0, 0.0],
	"engine_car": [-6.0, 8.0, 0.0],
	"engine_tank": [-3.0, 12.0, 0.0],
	"tracks_tank": [-4.0, 10.0, 0.0],
	"engine_plane": [-2.0, 25.0, 0.0],
	"wind": [-6.0, 10.0, 0.0],
}
## Sounds that repeat until stopped.
const LOOPS := ["engine_car", "engine_tank", "tracks_tank", "engine_plane", "wind"]
## Each vehicle kind's running sounds: [sound, speed (m/s) they top out at,
## pitch at rest and at that speed, dB at rest and at that speed]. Wind and
## tracks are silent at rest.
const ENGINES := {
	P.VEHICLE_CAR: [["engine_car", 25.0, Vector2(0.8, 2.0), Vector2(-3.0, 0.0)], ["wind", 25.0, Vector2(0.8, 1.2), Vector2(-40.0, -14.0)]],
	P.VEHICLE_TANK: [["engine_tank", 12.0, Vector2(0.85, 1.35), Vector2(-2.0, 0.0)], ["tracks_tank", 12.0, Vector2(0.6, 1.3), Vector2(-40.0, 0.0)]],
	P.VEHICLE_PLANE: [["engine_plane", 55.0, Vector2(0.8, 1.5), Vector2(-2.0, 0.0)], ["wind", 55.0, Vector2(0.7, 1.5), Vector2(-40.0, -4.0)]],
}
## Seconds for an engine to fade in when someone gets in, and out when the
## vehicle empties or blows up.
const ENGINE_FADE := 0.6
## A sound with a far version plays that one past this many metres.
const FAR_METRES := 45.0
## A shot passing closer than this to our ears snaps past them.
const FLYBY_METRES := 3.0
## Most sounds in the world playing at once. Past it, whichever reaches our
## ears quietest fades out to make room, or a new one quieter than all of
## them isn't played: near sounds win over far ones. Sounds without a
## position (ours) don't count and are never cut.
const MAX_WORLD_VOICES := 40
## Most sounds of one `key` (one shooter's shots, one player's feet) in the
## world at once: a burst's tails would fill every voice otherwise.
const KEY_VOICES := 3
## Seconds a sound cut to make room takes to fade out.
const CUT_FADE := 0.08
## A sound in the world that would reach our ears quieter than this, by its
## volume and distance, isn't played at all.
const INAUDIBLE_DB := -45.0
## A second play of the same `key` this soon after the first is dropped: a
## shotgun's pellets and a plane's two guns each come as a ShotFired of
## their own, and should sound like one shot.
const SAME_SOUND_MSEC := 30
## The countdown beeps for its last few seconds.
const BEEP_SECONDS := 3

## main.gd sets this: a player's team, or -1 with none.
var team_of: Callable
## 0 to 1, for every sound.
var volume := 1.0:
	set(v):
		volume = v
		AudioServer.set_bus_volume_db(0, linear_to_db(v))
		AudioServer.set_bus_mute(0, v <= 0.0)
var _takes := {}  # name -> Array of AudioStreamOggVorbis
## Sounds playing in the world, oldest first.
var _world: Array[AudioStreamPlayer3D] = []
var _last_played := {}  # key -> Time.get_ticks_msec()
var _phase := -1


func _ready() -> void:
	for sound in SOUNDS:
		_takes[sound] = _load(sound)
	# A dozen guns and a blast at once would clip; this keeps them in range.
	if AudioServer.get_bus_effect_count(0) == 0:
		var limiter := AudioEffectHardLimiter.new()
		limiter.ceiling_db = -0.5
		AudioServer.add_bus_effect(0, limiter)
	Net.rocket_exploded.connect(func(_rocket: int, pos: Vector3, _hit: bool) -> void: play_at("explosion", pos))
	Net.grenade_exploded.connect(func(_grenade: int, pos: Vector3, _hit: bool) -> void: play_at("explosion", pos))
	Net.barrel_exploded.connect(func(_barrel: int, pos: Vector3) -> void: play_at("explosion", pos))
	Net.vehicle_destroyed.connect(func(_vehicle: int, pos: Vector3) -> void: play_at("explosion_big", pos))
	Net.killed.connect(_on_killed)
	Net.objective_event.connect(_on_objective_event)
	Net.match_state.connect(_on_match_state)
	Net.disconnected.connect(func() -> void: _phase = -1)


## Plays `sound` without a position, `db` louder than usual, unless the same
## `key` played within SAME_SOUND_MSEC.
func play(sound: String, key := "", db := 0.0) -> void:
	var player := AudioStreamPlayer.new()
	if _start(player, sound, key):
		player.volume_db = SOUNDS[sound][0] + db


## Plays `sound` from `at`, `db` louder than usual, unless the same `key`
## played within SAME_SOUND_MSEC. Far off, its far version if it has one.
func play_at(sound: String, at: Vector3, key := "", db := 0.0) -> void:
	var distance := _ears().distance_to(at)
	var far := sound + "_far"
	if _takes.has(far) and distance > FAR_METRES:
		sound = far
	# Godot's inverse distance attenuation, which _place caps at the unit size.
	var heard: float = SOUNDS[sound][0] + db + minf(0.0, linear_to_db(SOUNDS[sound][1] / maxf(distance, 0.01)))
	if heard < INAUDIBLE_DB:
		return
	var quietest := _quietest()
	if _world.size() >= MAX_WORLD_VOICES and heard <= quietest.get_meta("heard"):
		return
	var player := AudioStreamPlayer3D.new()
	player.position = at
	if not _start(player, sound, key):
		return
	_place(player, sound, db)
	player.set_meta("key", key)
	player.set_meta("heard", heard)
	player.finished.connect(_world.erase.bind(player))
	_world.append(player)
	if not key.is_empty():
		var same := _world.filter(func(other: AudioStreamPlayer3D) -> bool: return other.get_meta("key") == key)
		for i in same.size() - KEY_VOICES:
			_cut(same[i])
	while _world.size() > MAX_WORLD_VOICES:
		_cut(_quietest())


## A shot went from `origin` to `end`. If it passed close by our ears on
## its way, it snaps past them.
func passed(origin: Vector3, end: Vector3, key: String) -> void:
	var ears := _ears()
	var near := Geometry3D.get_closest_point_to_segment(ears, origin, end)
	# Not as it leaves the gun, nor as it lands by us; the impact covers that.
	if near.distance_to(ears) < FLYBY_METRES and near.distance_to(origin) > FLYBY_METRES and near.distance_to(end) > 0.5:
		play_at("flyby", near, key)


## Where a shot stopped on the map or a vehicle.
func impact(at: Vector3, key: String) -> void:
	play_at("impact", at, key)


## Runs the engine sounds of a vehicle `kind` drawn by `model`, going
## `speed` m/s, while it's `running`, once a frame. They live on the model
## and go with it; stopped, they fade out over ENGINE_FADE.
func engine(model: Node3D, kind: int, running: bool, speed: float, delta: float) -> void:
	for layer in ENGINES.get(kind, []):
		var sound: String = layer[0]
		var player: AudioStreamPlayer3D = model.get_node_or_null(sound)
		if player == null:
			if not running or _takes[sound].is_empty():
				continue
			player = AudioStreamPlayer3D.new()
			player.name = sound
			player.stream = _takes[sound][0]
			player.set_meta("level", 0.0)
			model.add_child(player)
			# Not in step with every other vehicle of its kind.
			player.play(randf() * player.stream.get_length())
		var level := move_toward(player.get_meta("level"), 1.0 if running else 0.0, delta / ENGINE_FADE)
		player.set_meta("level", level)
		if level <= 0.0:
			player.queue_free()
			continue
		var fast := clampf(speed / layer[1], 0.0, 1.0)
		player.pitch_scale = lerpf(layer[2].x, layer[2].y, fast)
		_place(player, sound, lerpf(layer[3].x, layer[3].y, fast) + linear_to_db(level))


## The countdown shows `seconds`.
func counted(seconds: int) -> void:
	if seconds > 0 and seconds <= BEEP_SECONDS:
		play("beep")


## `sound`'s takes: NAME.ogg, or NAME_1.ogg and on. Loops are set to loop.
func _load(sound: String) -> Array:
	var paths: Array[String] = []
	if FileAccess.file_exists(PATH % sound):
		paths.append(PATH % sound)
	while paths.is_empty() or paths[-1] != PATH % sound:
		var take: String = PATH % ("%s_%d" % [sound, paths.size() + 1])
		if not FileAccess.file_exists(take):
			break
		paths.append(take)
	if paths.is_empty():
		push_error("can't find %s" % (PATH % sound))
	var takes := []
	for path in paths:
		var stream := AudioStreamOggVorbis.load_from_file(path)
		if stream == null:
			push_error("can't load %s" % path)
			continue
		stream.loop = sound in LOOPS
		takes.append(stream)
	return takes


func _ears() -> Vector3:
	var camera := get_viewport().get_camera_3d()
	return camera.global_position if camera != null else Vector3.ZERO


func _place(player: AudioStreamPlayer3D, sound: String, db: float) -> void:
	player.volume_db = SOUNDS[sound][0] + db
	player.unit_size = SOUNDS[sound][1]
	# The unit size is as loud as it gets; nearer isn't louder still.
	player.max_db = player.volume_db


## Sets `player` up to play a take of `sound` once and free itself, and adds
## it. Returns false, having freed it, when the same `key` just played.
func _start(player: Node, sound: String, key: String) -> bool:
	var now := Time.get_ticks_msec()
	var takes: Array = _takes.get(sound, [])
	if takes.is_empty() or (not key.is_empty() and now - _last_played.get(key, -SAME_SOUND_MSEC) < SAME_SOUND_MSEC):
		player.free()
		return false
	if not key.is_empty():
		_last_played[key] = now
	var spread: float = SOUNDS[sound][2]
	player.stream = takes.pick_random()
	player.pitch_scale = 1.0 + randf_range(-spread, spread)
	player.finished.connect(player.queue_free)
	add_child(player)
	player.play()
	return true


## The sound in the world that reaches our ears quietest, as it was when it
## started, or null with none.
func _quietest() -> AudioStreamPlayer3D:
	var found: AudioStreamPlayer3D = null
	for player in _world:
		if found == null or player.get_meta("heard") < found.get_meta("heard"):
			found = player
	return found


## Fades a sound in the world out over CUT_FADE and frees it, to make room.
func _cut(player: AudioStreamPlayer3D) -> void:
	_world.erase(player)
	var fade := player.create_tween()
	fade.tween_property(player, "volume_db", player.volume_db - 40.0, CUT_FADE)
	fade.tween_callback(player.queue_free)


func _on_killed(_killer: int, victim: int, _cause: int) -> void:
	if victim == Net.player_id:
		play("death")


## A fanfare when our team scores, a sting when the other one does. With no
## team (spectating, or a mode without them), every score is good news.
func _on_objective_event(kind: int, who: int, _index: int) -> void:
	match kind:
		P.OBJ_FLAG_TAKEN:
			play("flag_taken")
		P.OBJ_FLAG_DROPPED:
			play("flag_dropped")
		P.OBJ_FLAG_RETURNED:
			play("flag_returned")
		P.OBJ_FLAG_CAPTURED:
			_scored(team_of.call(who))
		P.OBJ_POINT_CAPTURED:
			_scored(who)
		P.OBJ_TURKEY:
			if who >= 0:
				play("turkey")


func _scored(team: int) -> void:
	var mine: int = team_of.call(Net.player_id) if Net.player_id >= 0 and not Net.spectating else -1
	play("score_bad" if mine >= 0 and team >= 0 and team != mine else "score_good")


## Drums and brass when a round starts and when it ends. The first state
## after joining tells us where the round is, not that it changed.
func _on_match_state(phase: int, _ends_at_tick: int, _score_limit: int, _winner: int, _winning_team: int) -> void:
	if _phase == P.PHASE_COUNTDOWN and phase == P.PHASE_PLAYING:
		play("go")
	elif _phase == P.PHASE_PLAYING and phase == P.PHASE_INTERMISSION:
		play("round_end")
	_phase = phase
