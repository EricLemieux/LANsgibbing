# Headless end-to-end check of the client net code against a running server.
#   godot --headless --path client --script res://tests/bot.gd -- [options]
# Every bot first walks from its spawn toward where it faces for three
# seconds, jumping twice, then sprinting, then crouch jumping (crouching
# just after a third jump, through the landing, then standing up), and
# checks that client prediction matched the server for every input,
# collisions included, and that snapshots showed it sprinting and crouched.
# Options:
#   --server HOST:PORT   default 127.0.0.1:7777
#   --name NAME          default "bot"
#   --id UUID            the ID to join with (default: a new one each run)
#   --climb METRES       the walk must stand on ground at least METRES up
#   --pickup WEAPON      then walk straight to the nearest spawner holding
#                        WEAPON, pick it up, and swap to the other slot and
#                        back if it holds a weapon (use an open map)
#   --players N          then wait until a snapshot shows N players
#   --hold SECONDS       stay connected this long after passing
#   --shoot              then shoot another player until they die, with
#                        whatever weapon is in hand, and check the hits it
#                        took against that weapon's damage. A rocket hits
#                        if its blast reaches them
#   --round-end          with --shoot: also expect that kill to end the round,
#                        our rating to rise above 1000 (needs a server with a
#                        database), and the next round to start
#   --victim             then stand still until killed and respawned
#   --strafe             with --victim: strafe left and right instead, and
#                        keep strafing while dead, with prediction exact
#                        through the respawn
#   --accuracy PCT       with --shoot: at least PCT% of shots must hit
#   --headshots          with --shoot: aim at the head and expect every hit
#                        to be a headshot (otherwise aim at the chest and
#                        expect none)
#   --colour RRGGBB      join with this colour (default: let the server pick)
#   --expect-colour RRGGBB
#                        before passing, our colour must be this, as told by
#                        PlayerJoined or a later PlayerColour
#   --trail METRES       with --shoot: aim this far behind a moving target's
#                        centre, so hits depend on lag compensation
#   --bad-version        send the wrong protocol version, expect a Reject
#   --expect-kick        then print "waiting to be kicked" and expect a
#                        Reject(Kicked) from the admin
#   --new-map NAME       after the walk, print "waiting for map NAME", wait
#                        for the admin to start a round on that map, then
#                        walk again on it, with prediction just as exact
#   --new-weapon WEAPON  with --new-map: expect to spawn there holding WEAPON
#   --drive              then walk to the nearest vehicle, get in (it must
#                        turn from grey to our colour), and drive it at
#                        another player until it runs them over, which must
#                        count as our roadkill. Then get out and walk again,
#                        with prediction just as exact
#   --ride               then walk to the nearest vehicle, get in, and sit
#                        there until it blows up, killing us, and we respawn
#   --shoot-vehicle      then, once someone's in a vehicle, shoot it until
#                        it blows up, and expect their kill
# Prints PASS or FAIL and exits 0 or 1.
extends SceneTree

const P := preload("res://net/protocol.gd")
const NetScript := preload("res://net/net.gd")
const Prediction := preload("res://game/prediction.gd")
const Interpolation := preload("res://game/interpolation.gd")
const WALK_INPUTS := P.TICK_RATE * 3
const JUMP_AT_SEQS := [85, 128, 154]
## Walk inputs from SPRINT_FROM sprint, then from CROUCH_FROM crouch, then
## from STAND_FROM walk standing up again, as later checks expect.
const SPRINT_FROM := 132
const CROUCH_FROM := 158
const STAND_FROM := 183
## With walls in the way the walk can stop early; it must cover at least this.
const MIN_WALK_METRES := 2.0

var net: Node
var prediction := Prediction.new()
## Other players as the game would draw them, a couple of ticks behind.
var interp := Interpolation.new()
var opts := {
	"server": "127.0.0.1:%d" % P.DEFAULT_PORT, "name": "bot", "id": "", "players": 0, "hold": 0.0,
	"shoot": false, "round_end": false, "victim": false, "bad_version": false,
	"expect_kick": false, "strafe": false, "accuracy": 0.0, "trail": 0.0, "headshots": false,
	"colour": P.NO_COLOUR, "expect_colour": -1, "climb": 0.0, "pickup": "", "new_map": "", "new_weapon": "",
	"drive": false, "ride": false, "shoot_vehicle": false,
}
var phase := "connecting"
var deadline := 20.0
var clock := 0.0
var next_send := 0.0
var sent := 0
## The last seq before this walk's first input: 0, or later for the walk on
## the --new-map map.
var walk_from := 0
var start_pos = null
## The highest the walk stood on the floor or a box, as predicted.
var highest_ground := 0.0
## Whether our snapshots during the walk showed us sprinting and crouched.
var saw_sprint := false
var saw_crouch := false
var latest := {}  # player_id -> entity from the newest snapshot
var vehicles := {}  # vehicle id -> vehicle from the newest snapshot
var latest_ack := 0
## The seq of our last interact press. We don't press again until a
## snapshot acks it, or a second press could undo the first unseen.
var interact_seq := 0
var saw_self_join := false
var reject_reason := 0
var hits := 0
var head_hits := 0
var my_colour := -1
var shots := 0
var died := false
var spawn_yaw = null
var saw_frozen := false
var phase_seen := []  # MatchState phases received, in order
var won_round := false
var my_rating := 0
## What each weapon spawner holds, from the server.
var pickups: Array = []
## The weapons our shots used, from ShotFired and RocketFired.
var shot_weapons: Array[int] = []
## Our rockets still in flight, by ID.
var my_rockets := {}
## Facing while fetching a weapon, kept once we're on top of it.
var fetch_yaw := 0.0
## The slot the swap check is swapping to, and how many swaps it has seen.
var swap_to := -1
var swaps := 0
## Where we spawned on the --new-map map, once its MapData has come.
var new_map_seen := false
var new_spawn = null
## For --drive and --ride: whether we've gone for a vehicle yet, how we
## died, and roadkills and explosion kills credited to us.
var boarded := false
var death_cause := -1
var roadkills := 0
var explosion_kills := 0
## For --shoot-vehicle: our shots that hit a vehicle, and whether we've seen
## one blow up.
var vehicle_hits := 0
var destroyed := false


func _initialize() -> void:
	_parse_args()
	net = NetScript.new()
	root.add_child(net)
	net.rejected.connect(func(r: int) -> void: reject_reason = r)
	net.player_joined.connect(func(id: int, n: String, colour: int) -> void:
		if id == net.player_id and n == opts.name:
			saw_self_join = true
			my_colour = colour)
	net.player_colour.connect(func(id: int, colour: int) -> void:
		if id == net.player_id:
			my_colour = colour)
	net.snapshot_received.connect(_on_snapshot)
	net.shot_fired.connect(func(shooter: int, _o: Vector3, _e: Vector3, hit: int, headshot: bool, weapon: int, vehicle: int) -> void:
		if shooter == net.player_id:
			shots += 1
			if not shot_weapons.has(weapon):
				shot_weapons.append(weapon)
			if vehicle >= 0:
				vehicle_hits += 1
			if hit >= 0:
				hits += 1
				if headshot:
					head_hits += 1)
	net.rocket_fired.connect(func(rocket: int, shooter: int, _t: int, _o: Vector3, _d: Vector3, _s: float) -> void:
		if shooter == net.player_id:
			shots += 1
			my_rockets[rocket] = true
			if not shot_weapons.has(P.WEAPON_ROCKET):
				shot_weapons.append(P.WEAPON_ROCKET))
	net.rocket_exploded.connect(func(rocket: int, _pos: Vector3, hit: bool) -> void:
		if my_rockets.erase(rocket) and hit:
			hits += 1)
	net.killed.connect(_on_killed)
	net.vehicle_destroyed.connect(func(id: int, pos: Vector3) -> void:
		print("vehicle %d blew up at %s" % [id, pos])
		destroyed = true)
	net.spawned.connect(func(id: int, pos: Vector3, yaw: float) -> void:
		if id == net.player_id:
			spawn_yaw = yaw
			if new_map_seen and new_spawn == null:
				new_spawn = pos)
	net.scoreboard.connect(func(rows: Array, _teams: Array) -> void:
		for row in rows:
			if row.player_id == net.player_id:
				my_rating = row.rating)
	net.map_loaded.connect(func(m, _mode: String) -> void:
		prediction.map = m
		if phase == "awaiting_map" and m.name == opts.new_map:
			new_map_seen = true)
	net.pickups.connect(func(weapons: Array, _health: Array, _barrels: Array) -> void: pickups = weapons)
	net.match_state.connect(func(phase: int, _ends: int, _limit: int, winner: int, _team: int) -> void:
		phase_seen.append(phase)
		if phase == P.PHASE_INTERMISSION and winner == net.player_id:
			won_round = true)
	net.disconnected.connect(_on_disconnected)
	if not opts.id.is_empty():
		net.user_id = opts.id
	if opts.bad_version:
		net.hello_version = P.PROTOCOL_VERSION + 1
	var parts: PackedStringArray = opts.server.rsplit(":", true, 1)
	var err: Error = net.connect_to_server(parts[0], int(parts[1]), opts.name, opts.colour)
	if err != OK:
		_finish("connect_to_server: %s" % error_string(err))


func _process(delta: float) -> bool:
	clock += delta
	interp.advance(delta)
	if clock > deadline:
		_finish("timeout in phase %s (ack %d, players %d)" % [phase, latest_ack, latest.size()])
	match phase:
		"connecting":
			if start_pos != null and spawn_yaw != null and prediction.map != null:
				phase = "walking"
				next_send = clock
		"walking":
			if _tick_due():
				var n := sent - walk_from + 1
				var buttons := P.BTN_JUMP if JUMP_AT_SEQS.has(n) else 0
				if n >= SPRINT_FROM and n < CROUCH_FROM:
					buttons |= P.BTN_SPRINT
				elif n >= CROUCH_FROM and n < STAND_FROM:
					buttons |= P.BTN_CROUCH
				sent = net.send_input(Vector2(0, 1), spawn_yaw, 0.0, buttons)
				prediction.apply(sent, Vector2(0, 1), spawn_yaw, buttons)
				if prediction.map.on_ground(prediction.state.pos):
					highest_ground = maxf(highest_ground, prediction.state.pos.y)
				if sent - walk_from == WALK_INPUTS:
					phase = "acking"
		"acking":
			if latest_ack == sent:
				_check_walk()
		"awaiting_map":
			_await_new_map()
		"waiting_players":
			if latest.size() >= opts.players:
				_pass()
		"fetching":
			if _tick_due():
				_fetch()
		"swapping":
			if _tick_due():
				_swap()
		"boarding":
			if _tick_due():
				_board()
		"driving":
			if _tick_due():
				_drive()
		"riding":
			var me: Dictionary = latest.get(net.player_id, {})
			if died and not me.is_empty() and me.alive and me.health == P.MAX_HEALTH and me.vehicle < 0:
				if death_cause != P.KILL_EXPLOSION:
					_finish("died to cause %d, expected an explosion" % death_cause)
					return false
				print("blown up, respawned at %s" % me.pos)
				_pass()
		"shooting_vehicle":
			if _tick_due():
				_shoot_vehicle()
		"shooting":
			if _tick_due():
				var target := _target()
				if target.is_empty():
					return false
				# Aim where the game would draw them: interpolated, a couple
				# of ticks in the past. Lag compensation makes that count.
				var seen := interp.sample(target.player_id)
				if seen.is_empty() or not seen.alive:
					return false
				# The newest snapshot is ahead of what we see, so it gives the
				# direction they're moving in.
				var ahead: Vector3 = target.pos - seen.pos
				ahead.y = 0.0
				var aim_at: Vector3 = seen.pos - ahead.normalized() * opts.trail
				# Aim from our eye at their chest or head, so a height
				# difference is fine.
				var height := P.PLAYER_HEIGHT - P.HEAD_RADIUS if opts.headshots else 1.0
				var eye: Vector3 = latest[net.player_id].pos + Vector3.UP * P.EYE_HEIGHT
				var d: Vector3 = aim_at + Vector3.UP * height - eye
				var yaw := atan2(-d.x, -d.z)
				var pitch := atan2(d.y, Vector2(d.x, d.z).length())
				# Aimed down the sights, so shots go where they aim.
				# Semi-automatic weapons need a new press for every shot.
				var buttons := P.BTN_FIRE | P.BTN_ZOOM
				var weapon := prediction.state.weapon()
				if weapon != P.WEAPON_NONE and not P.WEAPONS[weapon].automatic and prediction.state.prev_buttons & P.BTN_FIRE:
					buttons = P.BTN_ZOOM
				var seq: int = net.send_input(Vector2.ZERO, yaw, pitch, buttons, interp.render_tick)
				prediction.apply(seq, Vector2.ZERO, yaw, buttons)
		"round_end":
			# Intermission, then the next round.
			if won_round and my_rating > 1000 and phase_seen.back() == P.PHASE_PLAYING:
				print("won the round, rating now %d; next round started" % my_rating)
				_pass()
		"victim":
			if opts.strafe and _tick_due():
				# 2.5 m one way, then back, at full speed.
				sent += 1
				var dir := 1.0 if (sent / (P.TICK_RATE / 2)) % 2 == 0 else -1.0
				var seq: int = net.send_input(Vector2(dir, 0), spawn_yaw, 0.0)
				prediction.apply(seq, Vector2(dir, 0), spawn_yaw, 0)
			var me: Dictionary = latest.get(net.player_id, {})
			if died and not me.is_empty() and me.alive and me.health == P.MAX_HEALTH:
				if prediction.mispredictions > 0:
					_finish("prediction drifted through the respawn: %d misses, max error %.4f m" % [prediction.mispredictions, prediction.max_error])
					return false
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


func _on_snapshot(tick: int, last_input_seq: int, entities: Array, vehicle_list: Array) -> void:
	interp.push(tick, entities, vehicle_list)
	latest_ack = last_input_seq
	latest.clear()
	for e in entities:
		latest[e.player_id] = e
	vehicles.clear()
	for v in vehicle_list:
		vehicles[v.id] = v
	var me: Dictionary = latest.get(net.player_id, {})
	if me.is_empty():
		return
	if phase in ["walking", "acking"]:
		saw_sprint = saw_sprint or me.sprinting
		saw_crouch = saw_crouch or me.crouched
	if start_pos == null:
		start_pos = me.pos
		prediction.reset(me)
	else:
		prediction.reconcile(me, last_input_seq)


func _on_killed(killer: int, victim: int, cause: int) -> void:
	if killer == net.player_id and victim != killer:
		if cause == P.KILL_ROADKILL:
			print("ran over player %d" % victim)
			roadkills += 1
		elif cause == P.KILL_EXPLOSION:
			print("blew up player %d" % victim)
			explosion_kills += 1
			if opts.shoot_vehicle and phase == "shooting_vehicle":
				if not destroyed:
					_finish("an explosion kill without VehicleDestroyed")
					return
				print("%d of %d shots hit the vehicle" % [vehicle_hits, shots])
				_pass()
	if victim == net.player_id:
		death_cause = cause
	if opts.shoot and killer == net.player_id and phase == "shooting":
		if shot_weapons.size() != 1:
			_finish("shot with weapons %s, expected one" % [shot_weapons])
			return
		var stats: Dictionary = P.WEAPONS[shot_weapons[0]]
		var damage: int = stats.headshot_damage if opts.headshots else stats.damage
		var needed := ceili(float(P.MAX_HEALTH) / damage)
		if hits != needed:
			_finish("killed after %d %s hits, expected %d" % [hits, stats.name, needed])
			return
		if head_hits != (hits if opts.headshots else 0):
			_finish("%d of %d hits were headshots" % [head_hits, hits])
			return
		var accuracy := 100.0 * hits / maxi(shots, 1)
		print("killed player %d with %d %s hits (%d headshots) from %d shots (%.0f%%)" % [
			victim, hits, stats.name, head_hits, shots, accuracy])
		if accuracy < opts.accuracy:
			_finish("accuracy %.0f%% is under %.0f%%" % [accuracy, opts.accuracy])
			return
		if opts.round_end:
			phase = "round_end"
		else:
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
	var walked := Vector2(end.x - start_pos.x, end.z - start_pos.z).length()
	if walked < MIN_WALK_METRES:
		_finish("only walked %.2f m from %s to %s" % [walked, start_pos, end])
		return
	if prediction.mispredictions > 0 or prediction.max_error > 0.001:
		_finish("prediction drifted: %d misses, max error %.4f m" % [prediction.mispredictions, prediction.max_error])
		return
	if highest_ground < opts.climb:
		_finish("stood at most %.2f m up, expected %.2f m" % [highest_ground, opts.climb])
		return
	if not saw_sprint or not saw_crouch:
		_finish("snapshots never showed us %s" % ("sprinting" if not saw_sprint else "crouched"))
		return
	print("walked %.2f m to %s, standing up to %.2f m high; prediction max error %.5f m" % [walked, end, highest_ground, prediction.max_error])
	if not opts.new_map.is_empty() and walk_from == 0:
		print("waiting for map %s" % opts.new_map)
		phase = "awaiting_map"
		# The new round counts down before anyone can walk.
		deadline += P.COUNTDOWN_TICKS / float(P.TICK_RATE)
	elif (opts.drive or opts.ride) and not boarded:
		boarded = true
		fetch_yaw = spawn_yaw
		phase = "boarding"
	elif opts.pickup.is_empty():
		_next_phase()
	else:
		fetch_yaw = spawn_yaw
		phase = "fetching"


## Once a snapshot has us standing where we spawned on the new map, with its
## weapon spawners known, and the countdown is over, walks again from there.
func _await_new_map() -> void:
	var me: Dictionary = latest.get(net.player_id, {})
	if new_spawn == null or me.is_empty() or me.pos != new_spawn or pickups.size() != prediction.map.weapons.size():
		return
	if me.frozen:
		saw_frozen = true
		return
	if not saw_frozen:
		_finish("the round on %s started without a countdown" % opts.new_map)
		return
	if not opts.new_weapon.is_empty() and me.weapons != [P.weapon_id(opts.new_weapon), P.WEAPON_NONE]:
		_finish("spawned on %s holding %s, expected %s" % [opts.new_map, me.weapons, opts.new_weapon])
		return
	var holding: String = P.WEAPONS[me.weapon].name if me.weapon != P.WEAPON_NONE else "nothing"
	print("spawned on %s at %s holding %s" % [opts.new_map, me.pos, holding])
	start_pos = me.pos
	walk_from = sent
	phase = "walking"
	next_send = clock


func _next_phase() -> void:
	if opts.shoot_vehicle:
		phase = "shooting_vehicle"
	elif opts.shoot:
		phase = "shooting"
	elif opts.victim:
		phase = "victim"
	elif opts.players > 0:
		phase = "waiting_players"
	else:
		_pass()


## One tick of walking to the nearest spawner with the --pickup weapon and
## pressing pickup on it, until a snapshot puts the weapon in our hands.
func _fetch() -> void:
	var want := P.weapon_id(opts.pickup)
	if want < 0:
		_finish("no weapon called %s" % opts.pickup)
		return
	var me: Dictionary = latest[net.player_id]
	if me.weapon == want:
		if prediction.mispredictions > 0:
			_finish("prediction drifted fetching the %s: %d misses" % [opts.pickup, prediction.mispredictions])
			return
		print("picked up the %s: slots %s" % [opts.pickup, me.weapons])
		if me.weapons[1 - me.active_slot] == P.WEAPON_NONE:
			_next_phase()
		else:
			phase = "swapping"
		return
	var to := Vector3.INF
	for i in pickups.size():
		var d: Vector3 = prediction.map.weapons[i].pos - prediction.state.pos
		d.y = 0.0
		if pickups[i] == want and d.length() < to.length():
			to = d
	if to == Vector3.INF:
		return  # Wait for one to refill.
	var move := Vector2.ZERO
	var buttons := 0
	if to.length() > 0.3:
		fetch_yaw = atan2(-to.x, -to.z)
		move = Vector2(0, 1)
	else:
		buttons = _interact()
	_send_moving(move, buttons)


## One tick of swapping to the other weapon and back. Each swap is pressed
## once, as prediction shows it straight away, then confirmed by a snapshot.
func _swap() -> void:
	var me: Dictionary = latest[net.player_id]
	if swap_to < 0:
		swap_to = 1 - me.active_slot
	if me.active_slot == swap_to:
		swaps += 1
		print("swapped to the %s" % P.WEAPONS[me.weapon].name)
		if swaps == 2:
			_next_phase()
			return
		swap_to = 1 - swap_to
	var buttons := 0
	if prediction.state.active_slot != swap_to and not prediction.state.prev_buttons & P.BTN_SWAP:
		buttons = P.BTN_SWAP
	var seq: int = net.send_input(Vector2.ZERO, fetch_yaw, 0.0, buttons)
	prediction.apply(seq, Vector2.ZERO, fetch_yaw, buttons)


## One tick of walking to the nearest vehicle and pressing interact once in
## reach, until a snapshot puts us inside.
func _board() -> void:
	var me: Dictionary = latest[net.player_id]
	if me.vehicle >= 0:
		var car: Dictionary = vehicles.get(me.vehicle, {})
		if car.is_empty():
			return
		if me.seat == 0 and car.colour != my_colour:
			_finish("driving a %06x car, expected our colour %06x" % [car.colour, my_colour])
			return
		print("in vehicle %d, seat %d, colour %06x" % [me.vehicle, me.seat, car.colour])
		phase = "driving" if opts.drive else "riding"
		return
	var nearest := {}
	var middle := prediction.state.pos + Vector3.UP * (P.PLAYER_HEIGHT / 2)
	for id in vehicles:
		if nearest.is_empty() or vehicles[id].pos.distance_to(middle) < nearest.pos.distance_to(middle):
			nearest = vehicles[id]
	if nearest.is_empty():
		return
	if not opts.ride and nearest.colour != P.VEHICLE_COLOUR:
		_finish("an undriven vehicle is %06x, not grey" % nearest.colour)
		return
	var move := Vector2.ZERO
	var buttons := 0
	# A little inside the reach, as the server goes by where we stand now.
	if P.vehicle_distance(nearest.kind, nearest.pos, nearest.rot, middle) > P.VEHICLE_REACH - 0.4:
		var to: Vector3 = nearest.pos - prediction.state.pos
		fetch_yaw = atan2(-to.x, -to.z)
		move = Vector2(0, 1)
	else:
		buttons = _interact()
	_send_moving(move, buttons)


## Interact for the next input: pressed if it wasn't held on the last one
## and the server has simulated our last press.
func _interact() -> int:
	if prediction.state.prev_buttons & P.BTN_INTERACT or latest_ack < interact_seq:
		return 0
	return P.BTN_INTERACT


## Sends and predicts one input facing `fetch_yaw`, noting an interact press.
func _send_moving(move: Vector2, buttons: int) -> void:
	sent = net.send_input(move, fetch_yaw, 0.0, buttons)
	prediction.apply(sent, move, fetch_yaw, buttons)
	if buttons & P.BTN_INTERACT:
		interact_seq = sent


## One tick of driving flat out, steering at the first other living player,
## until we've run someone over. Then gets out, and walks again from there.
func _drive() -> void:
	var me: Dictionary = latest[net.player_id]
	var move := Vector2.ZERO
	var buttons := 0
	if roadkills > 0:
		if me.vehicle < 0:
			print("got out at %s" % me.pos)
			start_pos = me.pos
			walk_from = sent
			phase = "walking"
			return
		buttons = _interact()
	else:
		var car: Dictionary = vehicles.get(me.vehicle, {})
		if car.is_empty():
			_finish("our vehicle is gone")
			return
		var target := _target()
		var steer := 0.0
		if not target.is_empty():
			var ahead: Vector3 = car.rot * Vector3.FORWARD
			var to: Vector3 = target.pos - car.pos
			ahead.y = 0.0
			to.y = 0.0
			# Positive when they're to our left.
			steer = clampf(-2.0 * atan2(ahead.cross(to).y, ahead.dot(to)), -1.0, 1.0)
		move = Vector2(steer, 1.0)
	_send_moving(move, buttons)


## One tick of firing at a vehicle that has someone in it, aimed at its
## centre where we see it, pressing again for every shot.
func _shoot_vehicle() -> void:
	var target := -1
	for id in latest:
		if id != net.player_id and latest[id].vehicle >= 0:
			target = latest[id].vehicle
	var seen := interp.sample_vehicle(target) if target >= 0 else {}
	if seen.is_empty() or destroyed:
		return
	var eye: Vector3 = latest[net.player_id].pos + Vector3.UP * P.EYE_HEIGHT
	var d: Vector3 = seen.pos - eye
	var yaw := atan2(-d.x, -d.z)
	var pitch := atan2(d.y, Vector2(d.x, d.z).length())
	var buttons := P.BTN_ZOOM | (0 if prediction.state.prev_buttons & P.BTN_FIRE else P.BTN_FIRE)
	var seq: int = net.send_input(Vector2.ZERO, yaw, pitch, buttons, interp.render_tick)
	prediction.apply(seq, Vector2.ZERO, yaw, buttons)


func _pass() -> void:
	if opts.expect_colour >= 0:
		if my_colour != opts.expect_colour:
			_finish("our colour is %06x, expected %06x" % [my_colour, opts.expect_colour])
			return
		print("colour %06x" % my_colour)
	if opts.expect_kick:
		print("waiting to be kicked")
		phase = "awaiting_kick"
	elif opts.hold > 0.0:
		print("passed; holding for %.1f s" % opts.hold)
		phase = "holding"
		deadline = clock + opts.hold + 1.0
	else:
		_finish("")


func _on_disconnected() -> void:
	if opts.bad_version and reject_reason == P.REJECT_VERSION_MISMATCH:
		print("rejected: %s" % P.reject_text(reject_reason))
		_finish("")
	elif phase == "awaiting_kick" and reject_reason == P.REJECT_KICKED:
		print("kicked: %s" % P.reject_text(reject_reason))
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
			"--id":
				i += 1
				opts.id = args[i]
			"--players":
				i += 1
				opts.players = int(args[i])
			"--hold":
				i += 1
				opts.hold = float(args[i])
			"--shoot":
				opts.shoot = true
			"--round-end":
				opts.round_end = true
			"--victim":
				opts.victim = true
			"--bad-version":
				opts.bad_version = true
			"--expect-kick":
				opts.expect_kick = true
			"--strafe":
				opts.strafe = true
			"--accuracy":
				i += 1
				opts.accuracy = float(args[i])
			"--colour":
				i += 1
				opts.colour = args[i].hex_to_int()
			"--expect-colour":
				i += 1
				opts.expect_colour = args[i].hex_to_int()
			"--headshots":
				opts.headshots = true
			"--trail":
				i += 1
				opts.trail = float(args[i])
			"--climb":
				i += 1
				opts.climb = float(args[i])
			"--pickup":
				i += 1
				opts.pickup = args[i]
			"--new-map":
				i += 1
				opts.new_map = args[i]
			"--new-weapon":
				i += 1
				opts.new_weapon = args[i]
			"--drive":
				opts.drive = true
			"--ride":
				opts.ride = true
			"--shoot-vehicle":
				opts.shoot_vehicle = true
		i += 1
