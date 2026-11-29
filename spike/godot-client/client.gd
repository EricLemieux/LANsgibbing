# Wire-compatibility spike: connect to the rusty_enet echo server, send one
# unreliable packet on channel 0 and one reliable packet on channel 1, then
# check that both come back. Run with:
#   godot --headless --script client.gd [-- host port]
extends SceneTree

var conn := ENetConnection.new()
var peer: ENetPacketPeer
var expected := {0: "input seq=1", 1: "hello v1"}
var received := {}
var deadline := 0

func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	var address: String = args[0] if args.size() > 0 else "127.0.0.1"
	var port: int = int(args[1]) if args.size() > 1 else 7777
	var err := conn.create_host(1, 2)
	if err != OK:
		_finish("create_host failed: %s" % error_string(err))
		return
	peer = conn.connect_to_host(address, port, 2, 42)
	deadline = Time.get_ticks_msec() + 5000

func _process(_delta: float) -> bool:
	if Time.get_ticks_msec() > deadline:
		_finish("timeout; received %s" % received)
		return true
	var ev := conn.service()
	while ev[0] != ENetConnection.EVENT_NONE:
		match ev[0]:
			ENetConnection.EVENT_CONNECT:
				print("connected")
				peer.send(0, expected[0].to_utf8_buffer(), 0)  # 0 = unreliable, sequenced
				peer.send(1, expected[1].to_utf8_buffer(), ENetPacketPeer.FLAG_RELIABLE)
			ENetConnection.EVENT_RECEIVE:
				var ch: int = ev[3]
				var text := peer.get_packet().get_string_from_utf8()
				print("recv ch=%d %s" % [ch, text])
				received[ch] = text
			ENetConnection.EVENT_DISCONNECT:
				_finish("disconnected")
				return true
			ENetConnection.EVENT_ERROR:
				_finish("enet error")
				return true
		ev = conn.service()
	if received == expected:
		peer.peer_disconnect()
		conn.flush()
		_finish("")
		return true
	return false

func _finish(error: String) -> void:
	if error.is_empty():
		print("PASS")
		quit(0)
	else:
		print("FAIL: ", error)
		quit(1)
