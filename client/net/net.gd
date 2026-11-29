extends Node
## Autoload that owns the ENet connection. Polls it every frame and turns
## server messages into signals.

const P := preload("res://net/protocol.gd")

signal welcomed(player_id: int)
signal rejected(reason: int)
signal player_joined(player_id: int, player_name: String)
signal player_left(player_id: int)
signal snapshot_received(tick: int, last_input_seq: int, entities: Array)
## `hit` is the victim's player ID, or -1 for a miss.
signal shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int)
signal killed(killer: int, victim: int)
signal disconnected

enum State { DISCONNECTED, CONNECTING, JOINED }

var state := State.DISCONNECTED
var player_id := -1
## Sent in Hello. Tests override it to exercise the server's version check.
var hello_version := P.PROTOCOL_VERSION

var _conn: ENetConnection
var _peer: ENetPacketPeer
var _name := ""
var _input_seq := 0


func connect_to_server(address: String, port: int, player_name: String) -> Error:
	close()
	_conn = ENetConnection.new()
	var err := _conn.create_host(1, P.CHANNEL_COUNT)
	if err != OK:
		_conn = null
		return err
	_peer = _conn.connect_to_host(address, port, P.CHANNEL_COUNT)
	if _peer == null:
		close()
		return ERR_CANT_CONNECT
	_name = player_name
	state = State.CONNECTING
	return OK


## Disconnects without emitting `disconnected`.
func close() -> void:
	if _peer != null and _peer.get_state() == ENetPacketPeer.STATE_CONNECTED:
		_peer.peer_disconnect_now()
	if _conn != null:
		_conn.flush()
		_conn.destroy()
	_reset()


## Sends one tick of input and returns its sequence number, or 0 if not
## joined. Call once per physics tick.
func send_input(move: Vector2, yaw: float, pitch: float, buttons: int = 0) -> int:
	if state != State.JOINED:
		return 0
	_input_seq += 1
	_peer.send(P.CH_UNRELIABLE, P.encode_input(_input_seq, move, yaw, pitch, buttons), 0)
	_conn.flush()
	return _input_seq


func rtt_ms() -> int:
	if _peer == null:
		return 0
	return int(_peer.get_statistic(ENetPacketPeer.PEER_ROUND_TRIP_TIME))


func _process(_delta: float) -> void:
	while _conn != null:
		var ev := _conn.service()
		match ev[0]:
			ENetConnection.EVENT_NONE:
				return
			ENetConnection.EVENT_CONNECT:
				_peer.send(P.CH_RELIABLE, P.encode_hello(hello_version, _name), ENetPacketPeer.FLAG_RELIABLE)
			ENetConnection.EVENT_RECEIVE:
				_on_packet(_peer.get_packet())
			ENetConnection.EVENT_DISCONNECT, ENetConnection.EVENT_ERROR:
				_conn.destroy()
				_reset()
				disconnected.emit()
				return


func _on_packet(data: PackedByteArray) -> void:
	var msg := P.decode_server(data)
	if msg.is_empty():
		push_warning("dropping malformed server packet (%d bytes)" % data.size())
		return
	match msg.type:
		P.ID_WELCOME:
			player_id = msg.player_id
			state = State.JOINED
			welcomed.emit(player_id)
		P.ID_REJECT:
			rejected.emit(msg.reason)
		P.ID_PLAYER_JOINED:
			player_joined.emit(msg.player_id, msg.name)
		P.ID_PLAYER_LEFT:
			player_left.emit(msg.player_id)
		P.ID_SHOT_FIRED:
			shot_fired.emit(msg.shooter, msg.origin, msg.end, msg.hit)
		P.ID_KILLED:
			killed.emit(msg.killer, msg.victim)
		P.ID_SNAPSHOT:
			snapshot_received.emit(msg.tick, msg.last_input_seq, msg.entities)


func _reset() -> void:
	_conn = null
	_peer = null
	state = State.DISCONNECTED
	player_id = -1
	_input_seq = 0


func _exit_tree() -> void:
	close()
