# Headless end-to-end check of the client net code against a running server.
#   godot --headless --path client --script res://tests/bot.gd -- [options]
# Options:
#   --server HOST:PORT   default 127.0.0.1:7777
#   --name NAME          default "bot"
#   --players N          also wait until a snapshot shows N players
#   --hold SECONDS       stay connected this long after passing
#   --bad-version        send the wrong protocol version, expect a Reject
# Prints PASS or FAIL and exits 0 or 1.
extends SceneTree

const P := preload("res://net/protocol.gd")
const NetScript := preload("res://net/net.gd")
const FORWARD_INPUTS := P.TICK_RATE  # one second of "forward"

var net: Node
var opts := {"server": "127.0.0.1:%d" % P.DEFAULT_PORT, "name": "bot", "players": 0, "hold": 0.0, "bad_version": false}
var phase := "connecting"
var deadline := 0.0
var clock := 0.0
var next_send := 0.0
var sent := 0
var start_pos = null
var latest_pos = null
var latest_ack := 0
var latest_count := 0
var saw_self_join := false
var reject_reason := 0


func _initialize() -> void:
	_parse_args()
	net = NetScript.new()
	root.add_child(net)
	net.welcomed.connect(func(_id: int) -> void: phase = "settling")
	net.rejected.connect(func(r: int) -> void: reject_reason = r)
	net.player_joined.connect(func(id: int, n: String) -> void:
		if id == net.player_id and n == opts.name:
			saw_self_join = true)
	net.snapshot_received.connect(_on_snapshot)
	net.disconnected.connect(_on_disconnected)
	if opts.bad_version:
		net.hello_version = P.PROTOCOL_VERSION + 1
	var parts: PackedStringArray = opts.server.rsplit(":", true, 1)
	var err: Error = net.connect_to_server(parts[0], int(parts[1]), opts.name)
	if err != OK:
		_finish("connect_to_server: %s" % error_string(err))
	deadline = 10.0


func _process(delta: float) -> bool:
	clock += delta
	if clock > deadline:
		_finish("timeout in phase %s (ack %d, players %d)" % [phase, latest_ack, latest_count])
	match phase:
		"settling":
			# Wait for a snapshot so we know where we spawned.
			if start_pos != null:
				phase = "moving"
				next_send = clock
		"moving":
			if clock >= next_send:
				net.send_input(Vector2(0, 1), 0.0, 0.0)
				sent += 1
				next_send += 1.0 / P.TICK_RATE
				if sent == FORWARD_INPUTS:
					phase = "acking"
		"acking":
			if latest_ack == FORWARD_INPUTS:
				_check_movement()
		"waiting_players":
			if latest_count >= opts.players:
				_pass()
		"holding":
			if clock >= deadline - 1.0:
				_finish("")
	return false


func _on_snapshot(_tick: int, last_input_seq: int, entities: Array) -> void:
	latest_ack = last_input_seq
	latest_count = entities.size()
	for e in entities:
		if e.player_id == net.player_id:
			latest_pos = e.pos
			if start_pos == null:
				start_pos = e.pos


func _check_movement() -> void:
	if not saw_self_join:
		_finish("no PlayerJoined for ourselves")
		return
	var moved: Vector3 = latest_pos - start_pos
	# The server repeats the last input once the queue drains, so expect at
	# least one second's worth of travel toward -Z and none sideways.
	if -moved.z < P.MOVE_SPEED * 0.99 or absf(moved.x) > 0.001:
		_finish("unexpected movement %s" % moved)
		return
	print("moved %.2f m toward -Z after %d inputs" % [-moved.z, sent])
	if opts.players > 0:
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
			"--bad-version":
				opts.bad_version = true
		i += 1
