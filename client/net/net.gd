extends Node
## Autoload that owns the ENet connection. Polls it every frame and turns
## server messages into signals.

const P := preload("res://net/protocol.gd")
const GameMap := preload("res://net/map.gd")

## `player_id` is -1 when spectating.
signal welcomed(player_id: int)
signal rejected(reason: int)
signal player_joined(player_id: int, player_name: String, colour: int)
## A player's model colour changed (0xRRGGBB), e.g. to the one the server had
## saved for their name.
signal player_colour(player_id: int, colour: int)
signal player_renamed(player_id: int, player_name: String)
## Our rename didn't happen: P.REJECT_BAD_NAME or P.REJECT_NAME_TAKEN.
signal rename_refused(reason: int)
signal player_left(player_id: int)
## `vehicles` are the ones not destroyed: [{id, kind, pos, rot, health,
## colour, aim}]. `aim` is the turret's yaw and pitch, Vector2.ZERO without one.
signal snapshot_received(tick: int, last_input_seq: int, entities: Array, vehicles: Array)
## `hit` is the victim's player ID, or -1 for a miss. `vehicle` is the
## vehicle it hit instead, or -1.
signal shot_fired(shooter: int, origin: Vector3, end: Vector3, hit: int, headshot: bool, weapon: int, vehicle: int)
## `cause` is P.KILL_SHOT, P.KILL_ROADKILL, P.KILL_EXPLOSION, P.KILL_ROCKET,
## P.KILL_BARREL or P.KILL_GRENADE.
signal killed(killer: int, victim: int, cause: int)
## A vehicle blew up at `pos`. It's gone from snapshots until it respawns.
signal vehicle_destroyed(vehicle: int, pos: Vector3)
## A rocket left `origin` on server tick `tick`, flying along the unit
## vector `dir` at `speed` (m/s). Every rocket ends in `rocket_exploded`.
signal rocket_fired(rocket: int, shooter: int, tick: int, origin: Vector3, dir: Vector3, speed: float)
## `hit` is true if the blast reached a player other than the shooter.
signal rocket_exploded(rocket: int, pos: Vector3, hit: bool)
## The map's barrel `barrel` blew up, its blast at `pos`, the barrel's middle.
## It's gone until `pickups` says it's back.
signal barrel_exploded(barrel: int, pos: Vector3)
## Every grenade on its way, with every snapshot, just after
## `snapshot_received`: [{id, pos}].
signal grenades(tick: int, list: Array)
## A grenade blew up at `pos`. `hit` is true if the blast reached a player
## other than whoever threw it.
signal grenade_exploded(grenade: int, pos: Vector3, hit: bool)
## Where the mode's objectives are, with every snapshot, just after
## `snapshot_received`. `turkey` is turkey hunt's turkey (-1 for nobody or
## another mode). `flags` are capture the flag's, in map order: [{carrier
## (-1 for none), home, pos}]. `points` are conquest's, in map order: [{owner,
## capturer (team IDs, -1 for none), progress (0 to 1)}]. Both are empty in
## other modes.
signal objectives(turkey: int, flags: Array, points: Array)
## Something happened to an objective: `kind` is one of P.OBJ_*, `who` the
## player (a team for P.OBJ_POINT_CAPTURED, -1 for nobody) and `index` the
## flag or point.
signal objective_event(kind: int, who: int, index: int)
## `map` is a net/map.gd instance, already parsed and hash-checked. Comes
## again when an admin starts a round on another map.
signal map_loaded(map, mode: String)
signal spawned(player_id: int, pos: Vector3, yaw: float)
## rows: [{player_id, score, kills, deaths, rating, team}]; rating 0 means
## unknown, team -1 none. `teams` is each team's score by team ID, empty
## outside team modes.
signal scoreboard(rows: Array, teams: Array)
## `winner` is the player who won, `winning_team` the team; -1 for none or a
## draw.
signal match_state(phase: int, ends_at_tick: int, score_limit: int, winner: int, winning_team: int)
## What each of the map's weapon spawners holds, in map order (P.WEAPON_NONE
## when empty), and whether each health pack and barrel is there. Comes
## after `map_loaded`.
signal pickups(weapons: Array, health: Array, barrels: Array)
signal disconnected

enum State { DISCONNECTED, CONNECTING, JOINED }

var state := State.DISCONNECTED
## -1 until welcomed as a player, and while spectating.
var player_id := -1
## Watching rather than playing: in the game, but with no player of our own.
var spectating := false
## Sent in Hello. Tests override it to exercise the server's version check.
var hello_version := P.PROTOCOL_VERSION
## Our UUID, which the server knows us by whatever our name. The game sets
## the one in its settings; anything else (test bots) gets a new one each run.
var user_id := P.new_uuid()
## Set when MapData arrives, before `map_loaded` fires.
var map = null
## Why the last connection ended, if the client ended it.
var error := ""
## Walking a map alone (see walk()): joined, but with no server, so inputs
## go nowhere.
var offline := false

var _conn: ENetConnection
var _peer: ENetPacketPeer
var _name := ""
var _colour := P.NO_COLOUR
var _spectate := false
var _input_seq := 0


## `colour` is 0xRRGGBB, or P.NO_COLOUR to let the server pick (the colour
## it saved for this name last time, or a default). With `spectate`, joins
## to watch instead of play.
func connect_to_server(address: String, port: int, player_name: String, colour: int = P.NO_COLOUR, spectate := false) -> Error:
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
	_colour = colour
	_spectate = spectate
	error = ""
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


## Joins `m` (a parsed net/map.gd) with no server, as player 0, for
## game/walk.gd, which plays the server's part from there.
func walk(m) -> void:
	close()
	offline = true
	player_id = 0
	state = State.JOINED
	map = m
	welcomed.emit(player_id)
	map_loaded.emit(m, "walk")


## Leaves the server and reports it like any other disconnect.
func leave() -> void:
	close()
	disconnected.emit()


## Sends one tick of input and returns its sequence number, or 0 if not
## joined. Call once per physics tick. `view_tick` is the server tick other
## players are drawn at (Interpolation.render_tick); the server rewinds them
## to it when tracing this input's shot.
func send_input(move: Vector2, yaw: float, pitch: float, buttons: int = 0, view_tick: float = 0.0) -> int:
	if state != State.JOINED or spectating:
		return 0
	_input_seq += 1
	if offline:
		return _input_seq
	_peer.send(P.CH_UNRELIABLE, P.encode_input(_input_seq, move, yaw, pitch, buttons, view_tick), 0)
	_conn.flush()
	return _input_seq


## The name we're in the game under.
func player_name() -> String:
	return _name


## Asks the server to call us `player_name` from now on. It answers with
## `player_renamed` to everyone or `rename_refused` to us.
func rename(player_name: String) -> void:
	if state == State.JOINED and not spectating and not offline:
		_peer.send(P.CH_RELIABLE, P.encode_rename(player_name), ENetPacketPeer.FLAG_RELIABLE)


## The sequence number of the newest input sent, 0 before the first.
func last_input_seq() -> int:
	return _input_seq


func rtt_ms() -> int:
	if _peer == null:
		return 0
	return int(_peer.get_statistic(ENetPacketPeer.PEER_ROUND_TRIP_TIME))


## How much the round trip time varies, as ENet measures it.
func rtt_variance_ms() -> int:
	if _peer == null:
		return 0
	return int(_peer.get_statistic(ENetPacketPeer.PEER_ROUND_TRIP_TIME_VARIANCE))


func _process(_delta: float) -> void:
	while _conn != null:
		var ev := _conn.service()
		match ev[0]:
			ENetConnection.EVENT_NONE:
				return
			ENetConnection.EVENT_CONNECT:
				_peer.send(P.CH_RELIABLE, P.encode_hello(hello_version, _name, user_id, _colour, _spectate), ENetPacketPeer.FLAG_RELIABLE)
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
			spectating = player_id < 0
			state = State.JOINED
			welcomed.emit(player_id)
		P.ID_REJECT:
			rejected.emit(msg.reason)
		P.ID_PLAYER_JOINED:
			player_joined.emit(msg.player_id, msg.name, msg.colour)
		P.ID_PLAYER_COLOUR:
			player_colour.emit(msg.player_id, msg.colour)
		P.ID_PLAYER_RENAMED:
			if msg.player_id == player_id:
				_name = msg.name
			player_renamed.emit(msg.player_id, msg.name)
		P.ID_RENAME_REFUSED:
			rename_refused.emit(msg.reason)
		P.ID_PLAYER_LEFT:
			player_left.emit(msg.player_id)
		P.ID_SHOT_FIRED:
			shot_fired.emit(msg.shooter, msg.origin, msg.end, msg.hit, msg.headshot, msg.weapon, msg.vehicle)
		P.ID_KILLED:
			killed.emit(msg.killer, msg.victim, msg.cause)
		P.ID_VEHICLE_DESTROYED:
			vehicle_destroyed.emit(msg.vehicle, msg.pos)
		P.ID_ROCKET_FIRED:
			rocket_fired.emit(msg.rocket, msg.shooter, msg.tick, msg.origin, msg.dir, msg.speed)
		P.ID_ROCKET_EXPLODED:
			rocket_exploded.emit(msg.rocket, msg.pos, msg.hit)
		P.ID_BARREL_EXPLODED:
			barrel_exploded.emit(msg.barrel, msg.pos)
		P.ID_GRENADE_EXPLODED:
			grenade_exploded.emit(msg.grenade, msg.pos, msg.hit)
		P.ID_OBJECTIVE:
			objective_event.emit(msg.kind, msg.who, msg.index)
		P.ID_MAP_DATA:
			_on_map_data(msg)
		P.ID_SPAWNED:
			spawned.emit(msg.player_id, msg.pos, msg.yaw)
		P.ID_SCOREBOARD:
			scoreboard.emit(msg.rows, msg.teams)
		P.ID_MATCH_STATE:
			match_state.emit(msg.phase, msg.ends_at_tick, msg.score_limit, msg.winner, msg.winning_team)
		P.ID_PICKUPS:
			if map == null or msg.weapons.size() != map.weapons.size() or msg.health.size() != map.health_packs.size() \
					or msg.barrels.size() != map.barrels.size():
				push_warning("dropping Pickups for %d spawners, %d health packs and %d barrels" % [
					msg.weapons.size(), msg.health.size(), msg.barrels.size()])
				return
			pickups.emit(msg.weapons, msg.health, msg.barrels)
		P.ID_SNAPSHOT:
			if map != null:
				snapshot_received.emit(msg.tick, msg.last_input_seq, msg.entities, msg.vehicles)
				grenades.emit(msg.tick, msg.grenades)
				if msg.flags.size() != map.flags.size() and not msg.flags.is_empty() \
						or msg.points.size() != map.points.size() and not msg.points.is_empty():
					push_warning("dropping objectives for %d flags and %d points" % [msg.flags.size(), msg.points.size()])
					return
				objectives.emit(msg.turkey, msg.flags, msg.points)


func _on_map_data(msg: Dictionary) -> void:
	var m = GameMap.parse(msg.source)
	if GameMap.fnv1a(msg.source) != msg.hash:
		m.error = "hash mismatch"
	if not m.error.is_empty():
		_drop("server sent a bad map %s: %s" % [msg.name, m.error])
		return
	map = m
	map_loaded.emit(m, msg.mode)


## Ends the connection from our side and reports it like a disconnect.
func _drop(reason: String) -> void:
	push_warning(reason)
	close()
	error = reason
	disconnected.emit()


func _reset() -> void:
	_conn = null
	_peer = null
	state = State.DISCONNECTED
	player_id = -1
	spectating = false
	offline = false
	_input_seq = 0
	map = null


func _exit_tree() -> void:
	close()
