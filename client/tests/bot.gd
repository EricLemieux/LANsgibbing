# Headless end-to-end check of the client net code against a running server.
#   godot --headless --path client --script res://tests/bot.gd -- [options]
# Every bot first walks forward for one second, jumping partway, and checks
# that client prediction matched the server for every input.
# Options:
#   --server HOST:PORT   default 127.0.0.1:7777
#   --name NAME          default "bot"
#   --players N          then wait until a snapshot shows N players
#   --hold SECONDS       stay connected this long after passing
#   --shoot              then shoot another player until they die
#   --victim             then stand still until killed and respawned
#   --bad-version        send the wrong protocol version, expect a Reject
# Prints PASS or FAIL and exits 0 or 1.
extends SceneTree

const P := preload("res://net/protocol.gd")
const NetScript := preload("res://net/net.gd")
const Prediction := preload("res://game/prediction.gd")
const WALK_INPUTS := P.TICK_RATE  # one second
const JUMP_AT_SEQ := 5

var net: Node
var prediction := Prediction.new()
var opts := {
	"server": "127.0.0.1:%d" % P.DEFAULT_PORT, "name": "bot", "players": 0, "hold": 0.0,
	"shoot": false, "victim": false, "bad_version": false,
}
var phase := "connecting"
var deadline := 15.0
var clock := 0.0
var next_send := 0.0
var sent := 0
var start_pos = null
var latest := {}  # player_id -> entity from the newest snapshot
var latest_ack := 0
var saw_self_join := false
var reject_reason := 0
var hits := 0
var died := false


func _initialize() -> void:
	_parse_args()
	net = NetScript.new()
	root.add_child(net)
	net.rejected.connect(func(r: int) -> void: reject_reason = r)
	net.player_joined.connect(func(id: int, n: String) -> void:
		if id == net.player_id and n == opts.name:
			saw_self_join = true)
	net.snapshot_received.connect(_on_snapshot)
	net.shot_fired.connect(func(shooter: int, _o: Vector3, _e: Vector3, hit: int) -> void:
		if shooter == net.player_id and hit >= 0:
			hits += 1)
	net.killed.connect(_on_killed)
	net.disconnected.connect(_on_disconnected)
	if opts.bad_version:
		net.hello_version = P.PROTOCOL_VERSION + 1
	var parts: PackedStringArray = opts.server.rsplit(":", true, 1)
	var err: Error = net.connect_to_server(parts[0], int(parts[1]), opts.name)
	if err != OK:
		_finish("connect_to_server: %s" % error_string(err))


func _process(delta: float) -> bool:
	clock += delta
	if clock > deadline:
		_finish("timeout in phase %s (ack %d, players %d)" % [phase, latest_ack, latest.size()])
	match phase:
		"connecting":
			if start_pos != null:
				phase = "walking"
				next_send = clock
		"walking":
			if _tick_due():
				var buttons := P.BTN_JUMP if sent + 1 == JUMP_AT_SEQ else 0
				sent = net.send_input(Vector2(0, 1), 0.0, 0.0, buttons)
				prediction.apply(sent, Vector2(0, 1), 0.0, buttons)
				if sent == WALK_INPUTS:
					phase = "acking"
		"acking":
			if latest_ack == WALK_INPUTS:
				_check_walk()
		"waiting_players":
			if latest.size() >= opts.players:
				_pass()
		"shooting":
			if _tick_due():
				var target := _target()
				if target.is_empty():
					return false
				var me: Vector3 = latest[net.player_id].pos
				var d: Vector3 = target.pos - me
				var seq: int = net.send_input(Vector2.ZERO, atan2(-d.x, -d.z), 0.0, P.BTN_FIRE)
				prediction.apply(seq, Vector2.ZERO, atan2(-d.x, -d.z), P.BTN_FIRE)
		"victim":
			var me: Dictionary = latest.get(net.player_id, {})
			if died and not me.is_empty() and me.alive and me.health == P.MAX_HEALTH:
				print("respawned at %s" % me.pos)
				_pass()
		"holding":
			if clock >= deadline - 1.0:
				_finish("")
	return false


## True once per 1/TICK_RATE seconds of wall clock.
func _tick_due() -> bool:
	if clock < next_send:
		return false
	next_send += 1.0 / P.TICK_RATE
	return true


func _on_snapshot(_tick: int, last_input_seq: int, entities: Array) -> void:
	latest_ack = last_input_seq
	latest.clear()
	for e in entities:
		latest[e.player_id] = e
	var me: Dictionary = latest.get(net.player_id, {})
	if me.is_empty():
		return
	if start_pos == null:
		start_pos = me.pos
		prediction.reset(me.pos, me.alive)
	else:
		prediction.reconcile(me.pos, me.vel_y, me.alive, last_input_seq)


func _on_killed(killer: int, victim: int) -> void:
	if opts.shoot and killer == net.player_id and phase == "shooting":
		var needed := ceili(float(P.MAX_HEALTH) / P.WEAPON_DAMAGE)
		if hits != needed:
			_finish("killed after %d hits, expected %d" % [hits, needed])
			return
		print("killed player %d with %d hits" % [victim, hits])
		_pass()
	if victim == net.player_id:
		died = true


## The first other living player in the latest snapshot.
func _target() -> Dictionary:
	for id in latest:
		if id != net.player_id and latest[id].alive:
			return latest[id]
	return {}


func _check_walk() -> void:
	if not saw_self_join:
		_finish("no PlayerJoined for ourselves")
		return
	var end: Vector3 = latest[net.player_id].pos
	var moved: Vector3 = end - start_pos
	if absf(-moved.z - P.MOVE_SPEED) > 0.01 or absf(moved.x) > 0.001 or end.y != 0.0:
		_finish("unexpected movement %s" % moved)
		return
	if prediction.mispredictions > 0 or prediction.max_error > 0.001:
		_finish("prediction drifted: %d misses, max error %.4f m" % [prediction.mispredictions, prediction.max_error])
		return
	print("walked %.2f m with a jump; prediction max error %.5f m" % [-moved.z, prediction.max_error])
	if opts.shoot:
		phase = "shooting"
	elif opts.victim:
		phase = "victim"
	elif opts.players > 0:
		phase = "waiting_players"
	else:
		_pass()


func _pass() -> void:
	if opts.hold > 0.0:
		print("passed; holding for %.1f s" % opts.hold)
		phase = "holding"
		deadline = clock + opts.hold + 1.0
	else:
		_finish("")


func _on_disconnected() -> void:
	if opts.bad_version and reject_reason == P.REJECT_VERSION_MISMATCH:
		print("rejected: %s" % P.reject_text(reject_reason))
		_finish("")
	elif phase != "done":
		_finish("disconnected in phase %s (reject reason %d)" % [phase, reject_reason])


func _finish(error: String) -> void:
	if phase == "done":
		return
	phase = "done"
	net.close()
	if error.is_empty():
		print("PASS")
		quit(0)
	else:
		print("FAIL: ", error)
		quit(1)


func _parse_args() -> void:
	var args := OS.get_cmdline_user_args()
	var i := 0
	while i < args.size():
		match args[i]:
			"--server":
				i += 1
				opts.server = args[i]
			"--name":
				i += 1
				opts.name = args[i]
			"--players":
				i += 1
				opts.players = int(args[i])
			"--hold":
				i += 1
				opts.hold = float(args[i])
			"--shoot":
				opts.shoot = true
			"--victim":
				opts.victim = true
			"--bad-version":
				opts.bad_version = true
		i += 1
