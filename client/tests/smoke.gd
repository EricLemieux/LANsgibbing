extends Node
## Smoke test for the game client (game/main.gd and what it builds), run by
## `just e2e`. tests/smoke.tscn puts this node under the main scene, which
## joins a server full of AI bots from the command line:
##
##   godot --headless --path client --scene res://tests/smoke.tscn -- --connect 127.0.0.1:7790 --name smoke
##
## Headless Godot draws nothing, but every script still runs. Once joined, the
## driver fakes one of each event the client draws (a shot into a wall and one
## into a player, a rocket, a burning car, a barrel going off, grenades
## rolling and one going off, a kill, an
## intermission, a map change, and each objective mode's flags, points,
## turkey and news on the map's flags and points) by emitting Net's own signals, so it uses no names inside the
## client. The bots supply real ones. AI bots never sprint or crouch, so it
## also marks some of them as doing so in each snapshot, before the game
## sees it (this node is ready, and connects, before the main scene). It
## presses Escape to open the menu and again to close it. Then it drops the
## connection, joins again, and plays on. Last it joins once more as a
## spectator, fakes the events again, and follows the bots one after
## another, through their eyes and over their shoulder. It prints PASS and exits 0, or FAIL and exits 1 if
## a step never happens. Godot only logs script errors and carries on, so
## `just e2e` also fails if the output has any.

const P := preload("res://net/protocol.gd")
## Any wait longer than this has gone wrong.
const TIMEOUT := 15.0
## Real play, with the bots, after each join.
const PLAY_SECONDS := 4.0

var _tick := 0
var _others: Array[int] = []
var _vehicles: Array = []


func _ready() -> void:
	Net.snapshot_received.connect(_on_snapshot)
	_run()


func _on_snapshot(tick: int, _seq: int, entities: Array, vehicles: Array) -> void:
	_tick = tick
	_others.clear()
	for e in entities:
		if e.player_id != Net.player_id:
			_others.append(e.player_id)
			e.sprinting = e.player_id % 3 == 1
			e.crouched = e.player_id % 3 == 2
			e.zoomed = e.player_id % 3 == 0
	_vehicles = vehicles


func _run() -> void:
	var address: String = OS.get_cmdline_user_args()[OS.get_cmdline_user_args().find("--connect") + 1]
	var host_port := address.rsplit(":", true, 1)
	if not await _until(func() -> bool: return not _others.is_empty() and not _vehicles.is_empty(), "joined with bots and vehicles"):
		return
	await _fake_events()
	for i in 2:
		_press(KEY_ESCAPE)
		await get_tree().process_frame
	await _sleep(PLAY_SECONDS)

	# As if the server went away, then the player joins again.
	Net.close()
	Net.disconnected.emit()
	await _sleep(0.5)
	_tick = 0
	_others.clear()
	Net.connect_to_server(host_port[0], host_port[1].to_int(), "smoke")
	if not await _until(func() -> bool: return _tick > 0 and not _others.is_empty(), "joined again"):
		return
	await _fake_events()
	await _sleep(PLAY_SECONDS)

	# Back as a spectator.
	Net.close()
	Net.disconnected.emit()
	await _sleep(0.5)
	_tick = 0
	_others.clear()
	Net.connect_to_server(host_port[0], host_port[1].to_int(), "smoke", P.NO_COLOUR, true)
	if not await _until(func() -> bool: return _tick > 0 and not _others.is_empty() and Net.spectating, "spectating"):
		return
	await _fake_events()
	Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
	for action in ["fire", "fire", "swap", "zoom", "swap", "interact"]:
		_action(action)
		await _sleep(PLAY_SECONDS / 6)
	print("PASS")
	get_tree().quit(0)


func _fake_events() -> void:
	var other: int = _others[0]
	# A spectator has no player, so another stands in for it.
	var me := Net.player_id if not Net.spectating else _others[-1]
	var car: Dictionary = _vehicles[0]
	var here := Vector3(0, 1.5, 0)
	# Not ours: that would save the name in this machine's settings.
	Net.player_renamed.emit(other, "renamed")
	Net.rename_refused.emit(P.REJECT_NAME_TAKEN)
	# Into a wall, into a car and into a player.
	Net.shot_fired.emit(other, here, here + Vector3(5, 0, 0), -1, false, P.WEAPON_RIFLE, -1)
	Net.shot_fired.emit(other, here, car.pos, -1, false, P.WEAPON_PISTOL, car.id)
	Net.shot_fired.emit(me, here, here + Vector3(0, 0, 5), other, true, P.WEAPON_SNIPER, -1)
	# Ours and someone else's, both blowing up a few metres out.
	for shooter in [me, other]:
		Net.rocket_fired.emit(0xfff0 + shooter, shooter, _tick, here, Vector3.FORWARD, P.ROCKET_SPEED)
		Net.rocket_exploded.emit(0xfff0 + shooter, here + Vector3.FORWARD * 3, false)
	Net.vehicle_destroyed.emit(car.id, car.pos)
	# The map's first barrel, or one that isn't on the map.
	Net.barrel_exploded.emit(0, here + Vector3.BACK * 3)
	# Two grenades rolling along for a few snapshots, then one blowing up,
	# and one that was never seen.
	for i in 4:
		var rolled := Vector3.LEFT * 0.2 * i
		Net.grenades.emit(_tick + 1, [{"id": 7, "pos": here + rolled}, {"id": 65535, "pos": here - rolled}])
		await get_tree().process_frame
	Net.grenade_exploded.emit(7, here, true)
	Net.grenade_exploded.emit(8, here + Vector3.RIGHT, false)
	for cause in [P.KILL_SHOT, P.KILL_ROADKILL, P.KILL_EXPLOSION, P.KILL_ROCKET, P.KILL_BARREL, P.KILL_GRENADE]:
		Net.killed.emit(me, other, cause)
	Net.match_state.emit(P.PHASE_INTERMISSION, _tick + 30, 20, other, -1)
	Net.match_state.emit(P.PHASE_COUNTDOWN, _tick + P.COUNTDOWN_TICKS, 20, -1, -1)
	Net.match_state.emit(P.PHASE_PLAYING, _tick + 3000, 20, -1, -1)
	# A team round: both of us on teams, then blue winning it.
	Net.map_loaded.emit(Net.map, "team-deathmatch")
	var rows := [
		{"player_id": me, "score": 2, "kills": 2, "deaths": 0, "rating": 1000, "team": 0},
		{"player_id": other, "score": 1, "kills": 1, "deaths": 2, "rating": 0, "team": 1},
	]
	Net.scoreboard.emit(rows, [2, 3])
	Net.match_state.emit(P.PHASE_INTERMISSION, _tick + 30, 20, -1, 1)
	Net.match_state.emit(P.PHASE_PLAYING, _tick + 3000, 20, -1, -1)
	# Capture the flag: one flag carried by someone else, one by us, then
	# dropped; conquest: a point taken and one being taken. The map needs
	# flags and points for these to be drawn.
	Net.map_loaded.emit(Net.map, "capture-the-flag")
	var flags := []
	for base in Net.map.flags:
		flags.append({"carrier": other, "home": false, "pos": base.pos})
	if not flags.is_empty():
		flags[-1].carrier = me
	Net.objectives.emit(-1, flags, [])
	await get_tree().process_frame
	for kind in [P.OBJ_FLAG_TAKEN, P.OBJ_FLAG_DROPPED, P.OBJ_FLAG_RETURNED, P.OBJ_FLAG_CAPTURED]:
		Net.objective_event.emit(kind, me, 0)
	Net.objective_event.emit(P.OBJ_FLAG_RETURNED, -1, 0)
	Net.map_loaded.emit(Net.map, "conquest")
	var points := []
	for i in Net.map.points.size():
		points.append({"owner": i % 2, "capturer": 1 - i % 2, "progress": 0.4})
	Net.objectives.emit(-1, [], points)
	Net.objective_event.emit(P.OBJ_POINT_CAPTURED, 1, 0)
	await get_tree().process_frame
	for row in rows:
		row.team = -1
	Net.scoreboard.emit(rows, [])
	Net.map_loaded.emit(Net.map, "turkey-hunt")
	for turkey in [other, me, -1]:
		Net.objectives.emit(turkey, [], [])
		Net.objective_event.emit(P.OBJ_TURKEY, turkey, 0xff)
		await get_tree().process_frame
	Net.map_loaded.emit(Net.map, "free-for-all")
	Net.objectives.emit(-1, [], [])


## Presses and lets go of a key.
func _press(key: Key) -> void:
	for down in [true, false]:
		var ev := InputEventKey.new()
		ev.keycode = key
		ev.physical_keycode = key
		ev.pressed = down
		Input.parse_input_event(ev)


## Presses and lets go of an action.
func _action(action: String) -> void:
	for down in [true, false]:
		var ev := InputEventAction.new()
		ev.action = action
		ev.pressed = down
		Input.parse_input_event(ev)


## Waits for `done` to return true, or fails naming `what`.
func _until(done: Callable, what: String) -> bool:
	var waited := 0.0
	while not done.call():
		if waited > TIMEOUT:
			print("FAIL: never %s" % what)
			get_tree().quit(1)
			return false
		await get_tree().process_frame
		waited += get_process_delta_time()
	return true


func _sleep(seconds: float) -> void:
	await get_tree().create_timer(seconds).timeout
