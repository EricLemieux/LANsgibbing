extends Node3D
## Sound effects. Each one is a WAV file in res://sounds/ that
## tools/make_sounds.py synthesises (`just sounds`). They're read at run time
## with AudioStreamWAV.load_from_file rather than imported, like the gun
## models, so a fresh clone needs no import step; their .import files say
## `importer="keep"`.
##
## Sounds in the world play from where they happened, through the camera's
## ears; our own shots, hits and hurts, and the round's and objectives'
## announcements, play without a position. This node handles the
## explosions, kills, objectives and round itself; main.gd calls play() and
## play_at() for the rest, since only it knows which shots are ours.

const P := preload("res://net/protocol.gd")
const PATH := "res://sounds/%s.wav"
## Per sound: [volume in dB, unit size in metres (inside it a sound plays
## at full volume; at twice it, 6 dB down), pitch spread (each play is
## pitched up or down by up to this fraction)]. Every file in res://sounds/
## needs a line.
const SOUNDS := {
	"pistol": [0.0, 12.0, 0.05],
	"rifle": [-2.0, 12.0, 0.05],
	"sniper": [2.0, 20.0, 0.03],
	"shotgun": [1.0, 14.0, 0.04],
	"rocket": [0.0, 12.0, 0.05],
	"explosion": [4.0, 25.0, 0.1],
	"explosion_big": [6.0, 35.0, 0.08],
	"reload": [-8.0, 4.0, 0.05],
	"reload_done": [-8.0, 4.0, 0.05],
	"throw": [-6.0, 4.0, 0.05],
	"pickup": [-6.0, 0.0, 0.05],
	"hit": [-6.0, 0.0, 0.0],
	"headshot": [-3.0, 0.0, 0.0],
	"kill": [-4.0, 0.0, 0.0],
	"hurt": [-3.0, 0.0, 0.08],
	"death": [-2.0, 0.0, 0.0],
	"heal": [-6.0, 0.0, 0.0],
	"beep": [-6.0, 0.0, 0.0],
	"go": [-4.0, 0.0, 0.0],
	"round_end": [-6.0, 0.0, 0.0],
	"score_good": [-4.0, 0.0, 0.0],
	"score_bad": [-4.0, 0.0, 0.0],
	"flag_taken": [-6.0, 0.0, 0.0],
	"flag_dropped": [-6.0, 0.0, 0.0],
	"flag_returned": [-6.0, 0.0, 0.0],
	"turkey": [-3.0, 0.0, 0.0],
}
## Most sounds playing at once. Past it, new ones are dropped.
const MAX_VOICES := 48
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
var _streams := {}  # name -> AudioStreamWAV
var _voices := 0
var _last_played := {}  # key -> Time.get_ticks_msec()
var _phase := -1


func _ready() -> void:
	for sound in SOUNDS:
		var stream := AudioStreamWAV.load_from_file(PATH % sound)
		if stream == null:
			push_error("can't load %s" % (PATH % sound))
		_streams[sound] = stream
	Net.rocket_exploded.connect(func(_rocket: int, pos: Vector3, _hit: bool) -> void: play_at("explosion", pos))
	Net.grenade_exploded.connect(func(_grenade: int, pos: Vector3, _hit: bool) -> void: play_at("explosion", pos))
	Net.barrel_exploded.connect(func(_barrel: int, pos: Vector3) -> void: play_at("explosion", pos))
	Net.vehicle_destroyed.connect(func(_vehicle: int, pos: Vector3) -> void: play_at("explosion_big", pos))
	Net.killed.connect(_on_killed)
	Net.objective_event.connect(_on_objective_event)
	Net.match_state.connect(_on_match_state)
	Net.disconnected.connect(func() -> void: _phase = -1)


## Plays `sound` without a position, unless the same `key` played within
## SAME_SOUND_MSEC.
func play(sound: String, key := "") -> void:
	var player := AudioStreamPlayer.new()
	if _start(player, sound, key):
		player.volume_db = SOUNDS[sound][0]


## Plays `sound` from `at`, unless the same `key` played within
## SAME_SOUND_MSEC.
func play_at(sound: String, at: Vector3, key := "") -> void:
	var player := AudioStreamPlayer3D.new()
	player.position = at
	if _start(player, sound, key):
		player.volume_db = SOUNDS[sound][0]
		player.unit_size = SOUNDS[sound][1]
		# The unit size is as loud as it gets; nearer isn't louder still.
		player.max_db = SOUNDS[sound][0]


## The countdown shows `seconds`.
func counted(seconds: int) -> void:
	if seconds > 0 and seconds <= BEEP_SECONDS:
		play("beep")


## Sets `player` up to play `sound` once and free itself, and adds it.
## Returns false, having freed it, when the sound is dropped.
func _start(player: Node, sound: String, key: String) -> bool:
	var now := Time.get_ticks_msec()
	if _streams.get(sound) == null or _voices >= MAX_VOICES \
			or (not key.is_empty() and now - _last_played.get(key, -SAME_SOUND_MSEC) < SAME_SOUND_MSEC):
		player.free()
		return false
	if not key.is_empty():
		_last_played[key] = now
	var spread: float = SOUNDS[sound][2]
	player.stream = _streams[sound]
	player.pitch_scale = 1.0 + randf_range(-spread, spread)
	player.finished.connect(func() -> void:
		_voices -= 1
		player.queue_free())
	_voices += 1
	add_child(player)
	player.play()
	return true


func _on_killed(killer: int, victim: int, _cause: int) -> void:
	if victim == Net.player_id:
		play("death")
	elif killer == Net.player_id:
		play("kill")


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


## A horn when a round starts and when it ends. The first state after
## joining tells us where the round is, not that it changed.
func _on_match_state(phase: int, _ends_at_tick: int, _score_limit: int, _winner: int, _winning_team: int) -> void:
	if _phase == P.PHASE_COUNTDOWN and phase == P.PHASE_PLAYING:
		play("go")
	elif _phase == P.PHASE_PLAYING and phase == P.PHASE_INTERMISSION:
		play("round_end")
	_phase = phase
