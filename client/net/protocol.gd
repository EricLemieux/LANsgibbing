## Wire format. Mirrors protocol/PROTOCOL.md and server/src/protocol.rs; keep
## all three in sync.

const PROTOCOL_VERSION := 1
const TICK_RATE := 30
const MAX_PLAYERS := 16
const MAX_NAME_BYTES := 16
const MOVE_SPEED := 5.0
const ARENA_HALF_SIZE := 20.0
const MAX_PITCH := 1.55
const DEFAULT_PORT := 7777

const CH_UNRELIABLE := 0
const CH_RELIABLE := 1
const CHANNEL_COUNT := 2

const ID_HELLO := 0x01
const ID_WELCOME := 0x02
const ID_REJECT := 0x03
const ID_PLAYER_JOINED := 0x04
const ID_PLAYER_LEFT := 0x05
const ID_INPUT := 0x10
const ID_SNAPSHOT := 0x20

const REJECT_VERSION_MISMATCH := 1
const REJECT_SERVER_FULL := 2
const REJECT_BAD_NAME := 3
const REJECT_PROTOCOL_ERROR := 4

const SNAPSHOT_HEADER_BYTES := 10
const SNAPSHOT_ENTITY_BYTES := 21


static func reject_text(reason: int) -> String:
	match reason:
		REJECT_VERSION_MISMATCH: return "client and server versions differ"
		REJECT_SERVER_FULL: return "server is full"
		REJECT_BAD_NAME: return "name must be 1-%d bytes with no leading or trailing spaces" % MAX_NAME_BYTES
		REJECT_PROTOCOL_ERROR: return "protocol error"
	return "unknown reason %d" % reason


static func encode_hello(version: int, player_name: String) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.put_u8(ID_HELLO)
	b.put_u16(version)
	_put_str(b, player_name)
	return b.data_array


static func encode_input(seq: int, move: Vector2, yaw: float, pitch: float, buttons: int) -> PackedByteArray:
	var b := StreamPeerBuffer.new()
	b.put_u8(ID_INPUT)
	b.put_u32(seq)
	b.put_float(move.x)
	b.put_float(move.y)
	b.put_float(yaw)
	b.put_float(pitch)
	b.put_u8(buttons)
	return b.data_array


## Returns a Dictionary with a "type" key set to the message ID, or an empty
## Dictionary if the packet is malformed.
static func decode_server(data: PackedByteArray) -> Dictionary:
	var n := data.size()
	if n == 0:
		return {}
	var b := StreamPeerBuffer.new()
	b.data_array = data
	var id := b.get_u8()
	var msg := {"type": id}
	match id:
		ID_WELCOME:
			if n != 8:
				return {}
			msg.player_id = b.get_u8()
			msg.tick_rate = b.get_u16()
			msg.server_tick = b.get_u32()
		ID_REJECT:
			if n != 2:
				return {}
			msg.reason = b.get_u8()
		ID_PLAYER_JOINED:
			if n < 3:
				return {}
			msg.player_id = b.get_u8()
			var name_len := b.get_u8()
			if n != 3 + name_len:
				return {}
			msg.name = b.get_data(name_len)[1].get_string_from_utf8()
		ID_PLAYER_LEFT:
			if n != 2:
				return {}
			msg.player_id = b.get_u8()
		ID_SNAPSHOT:
			if n < SNAPSHOT_HEADER_BYTES:
				return {}
			msg.tick = b.get_u32()
			msg.last_input_seq = b.get_u32()
			var count := b.get_u8()
			if n != SNAPSHOT_HEADER_BYTES + count * SNAPSHOT_ENTITY_BYTES:
				return {}
			var entities := []
			for i in count:
				var e := {}
				e.player_id = b.get_u8()
				var x := b.get_float()
				var y := b.get_float()
				var z := b.get_float()
				e.pos = Vector3(x, y, z)
				e.yaw = b.get_float()
				e.pitch = b.get_float()
				entities.append(e)
			msg.entities = entities
		_:
			return {}
	return msg


static func _put_str(b: StreamPeerBuffer, s: String) -> void:
	var bytes := s.to_utf8_buffer()
	if bytes.size() > 255:
		bytes = bytes.slice(0, 255)
	b.put_u8(bytes.size())
	b.put_data(bytes)
