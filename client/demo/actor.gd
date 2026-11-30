extends Node
## A scripted player for the demo, on its own connection and predicted the
## way the real client predicts. demo.gd tells it where to walk, which way to
## face, what to press and how to drive, and it sends one input per physics
## tick, so the server simulates it every tick like any other player.

const P := preload("res://net/protocol.gd")
const NetScript := preload("res://net/net.gd")
const Prediction := preload("res://game/prediction.gd")

## A walk ends this close to its goal, in metres.
const ARRIVED := 0.01
## Inputs a press holds its buttons for. The server keeps only its newest few
## queued inputs, so a burst after a slow frame can drop one, and a press on
## a single input could be lost. Holding a few is still only one press.
const PRESS_TICKS := 3

signal arrived

var net: Node
var prediction := Prediction.new()
## Our entity in the newest snapshot, empty until the first one.
var me := {}
## Vehicles in the newest snapshot, by ID.
var vehicles := {}
## Our vehicle's velocity between the last two snapshots, zero on foot.
var vehicle_vel := Vector3.ZERO
## Where we face and aim, in radians. Walking turns us to face the way we go.
var yaw := 0.0
var pitch := 0.0
## Steering and throttle while in a vehicle, -1 to 1 each.
var drive := Vector2.ZERO

var _goal = null  # Vector3 we're walking to, or null
var _press := 0  # buttons pressed for the next _press_ticks inputs
var _press_ticks := 0
var _tick := 0
var _turn: Tween


func join(address: String, port: int, player_name: String, colour: int) -> void:
	name = player_name
	net = NetScript.new()
	add_child(net)
	net.map_loaded.connect(func(m, _mode: String) -> void: prediction.map = m)
	net.snapshot_received.connect(_on_snapshot)
	net.spawned.connect(func(id: int, _pos: Vector3, spawn_yaw: float) -> void:
		if id == net.player_id:
			yaw = spawn_yaw)
	net.connect_to_server(address, port, player_name, colour)


## Joined, with the map and a snapshot that has us in it.
func joined() -> bool:
	return not me.is_empty() and prediction.map != null


## Walks straight to `pos`, facing the way we go. Nothing steers round walls.
func walk_to(pos: Vector3) -> void:
	_goal = pos
	await arrived


## Walks through `points` in turn.
func walk_path(points: Array) -> void:
	for p in points:
		await walk_to(p)


## Turns to `to_yaw` over `seconds`, the short way round.
func turn_to(to_yaw: float, seconds: float) -> void:
	if _turn != null:
		_turn.kill()
	var from := yaw
	var to := from + wrapf(to_yaw - from, -PI, PI)
	_turn = create_tween()
	_turn.tween_method(func(y: float) -> void: yaw = y, from, to, seconds).set_trans(Tween.TRANS_SINE)
	await _turn.finished


## Faces and aims at `point` at once.
func aim_at(point: Vector3) -> void:
	var d := point - (prediction.state.pos + Vector3.UP * P.EYE_HEIGHT)
	yaw = atan2(-d.x, -d.z)
	pitch = atan2(d.y, Vector2(d.x, d.z).length())


## The yaw that faces from `from` toward `to`.
static func yaw_towards(from: Vector3, to: Vector3) -> float:
	return atan2(from.x - to.x, from.z - to.z)


## Presses `buttons` for PRESS_TICKS inputs, then lets go.
func press(buttons: int) -> void:
	_press |= buttons
	_press_ticks = PRESS_TICKS


## The vehicle we're in, from the newest snapshot, or {}.
func vehicle() -> Dictionary:
	return vehicles.get(me.get("vehicle", -1), {})


func _physics_process(_delta: float) -> void:
	if not joined():
		return
	var s := prediction.state
	var move := Vector2.ZERO
	if s.vehicle >= 0:
		move = drive
	elif _goal != null:
		var to: Vector3 = _goal - s.pos
		to.y = 0.0
		if to.length() <= ARRIVED:
			_goal = null
			arrived.emit()
		else:
			yaw = atan2(-to.x, -to.z)
			# The last stride is a short one, so we stop right on the goal.
			move = Vector2(0, minf(to.length() / (P.MOVE_SPEED / P.TICK_RATE), 1.0))
	var buttons := _press
	_press_ticks -= 1
	if _press_ticks <= 0:
		_press = 0
	# No lag compensation needed: these players only fire rockets.
	var seq: int = net.send_input(move, yaw, pitch, buttons, _tick)
	prediction.apply(seq, move, yaw, buttons)


func _on_snapshot(tick: int, last_input_seq: int, entities: Array, vehicle_list: Array) -> void:
	var ticks := tick - _tick
	var was := vehicle()
	_tick = tick
	vehicles.clear()
	for v in vehicle_list:
		vehicles[v.id] = v
	for e in entities:
		if e.player_id != net.player_id:
			continue
		if me.is_empty():
			prediction.reset(e)
		else:
			prediction.reconcile(e, last_input_seq)
		me = e
	var now := vehicle()
	vehicle_vel = Vector3.ZERO
	if not was.is_empty() and not now.is_empty() and was.id == now.id and ticks > 0:
		vehicle_vel = (now.pos - was.pos) / ticks * P.TICK_RATE
