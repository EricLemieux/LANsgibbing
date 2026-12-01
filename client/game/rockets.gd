extends Node3D
## Rockets in flight. They aren't in snapshots: RocketFired says where and
## when one left, so each is drawn along that line (see update) until it
## reaches where RocketExploded put it. Rockets are under this node, which
## sits at the origin, and go when the map changes or the connection drops.

const P := preload("res://net/protocol.gd")
const Effects := preload("res://game/effects.gd")
const Interpolation := preload("res://game/interpolation.gd")
const Models := preload("res://game/models.gd")
## A rocket starts trailing smoke this far out (m), clear of the shooter's
## view.
const TRAIL_START := 1.5

## Where blasts go off.
var effects: Effects
## Rockets in flight: their node, who fired them, the tick they left
## `origin` along `dir` at `speed`, and where they blew up once the server
## says (null until then).
var _rockets := {}  # id -> {node, shooter, tick, origin, dir, speed, end}


func _ready() -> void:
	Net.rocket_fired.connect(_on_rocket_fired)
	Net.rocket_exploded.connect(_on_rocket_exploded)
	Net.map_loaded.connect(func(_map, _mode: String) -> void: clear())
	Net.disconnected.connect(clear)


## Puts each rocket where it is at `render_tick`, the tick other players
## are drawn at. Ours are drawn that far ahead, at about the tick we're
## predicted at, so they leave from where we stand. A rocket the server
## says blew up goes off when it's drawn reaching that point.
func update(render_tick: float) -> void:
	for id in _rockets.keys():
		var r: Dictionary = _rockets[id]
		var now := render_tick
		if r.shooter == Net.player_id:
			now += Interpolation.DELAY_TICKS
		var flown: float = maxf(now - r.tick, 0.0) * r.speed / P.TICK_RATE
		if r.end != null and flown >= r.origin.distance_to(r.end):
			_end_rocket(id)
			continue
		var node: Node3D = r.node
		var to: Vector3 = r.origin + r.dir * flown
		# Smoke comes from the whole stretch flown since the last frame, but
		# none of it nearer the shooter than TRAIL_START.
		var moved := minf(node.position.distance_to(to), maxf(flown - TRAIL_START, 0.0))
		var trail: CPUParticles3D = node.get_node("Trail")
		trail.position.z = 0.2 + moved / 2
		trail.emission_box_extents.z = maxf(moved / 2, 0.05)
		node.position = to
		node.visible = now >= r.tick
		var smoking := node.visible and flown > TRAIL_START
		if trail.emitting != smoking:
			trail.emitting = smoking


## Drops every rocket and trail without blowing anything up.
func clear() -> void:
	_rockets.clear()
	for child in get_children():
		child.queue_free()


func _on_rocket_fired(id: int, shooter: int, tick: int, origin: Vector3, dir: Vector3, speed: float) -> void:
	if Net.map == null:
		return
	# A shell pointing where it flies, with a flame at the back.
	var node := Node3D.new()
	node.basis = Basis.looking_at(dir, Vector3.UP if absf(dir.y) < 0.99 else Vector3.BACK)
	node.position = origin
	node.visible = false
	var shell := StandardMaterial3D.new()
	shell.albedo_color = Color(0.3, 0.32, 0.28)
	node.add_child(Models.box(Vector3.ZERO, Vector3(0.1, 0.1, 0.4), shell))
	var flame := StandardMaterial3D.new()
	flame.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	flame.albedo_color = Color(1.0, 0.75, 0.35)
	node.add_child(Models.box(Vector3(0, 0, 0.24), Vector3(0.07, 0.07, 0.08), flame))
	var glow := OmniLight3D.new()
	glow.light_color = Color(1.0, 0.6, 0.25)
	glow.light_energy = 1.5
	glow.omni_range = 3.0
	glow.position.z = 0.3
	node.add_child(glow)
	node.add_child(_rocket_trail())
	add_child(node)
	_rockets[id] = {"node": node, "shooter": shooter, "tick": tick, "origin": origin, "dir": dir, "speed": speed, "end": null}


func _on_rocket_exploded(id: int, pos: Vector3, _hit: bool) -> void:
	if not _rockets.has(id):
		effects.explode(pos, Effects.ROCKET_BLAST_SIZE)
		return
	# It goes off once it's drawn getting there; see update.
	_rockets[id].end = pos


## Blows up a rocket where the server said it did. Its smoke trail stays
## behind and fades.
func _end_rocket(id: int) -> void:
	var r: Dictionary = _rockets[id]
	_rockets.erase(id)
	var trail: CPUParticles3D = r.node.get_node("Trail")
	trail.emitting = false
	trail.reparent(self)
	get_tree().create_timer(trail.lifetime).timeout.connect(trail.queue_free)
	r.node.queue_free()
	effects.explode(r.end, Effects.ROCKET_BLAST_SIZE)


## Smoke puffs that hang where a rocket has been, growing and fading. They
## come from a strip behind it as long as it flew since the last frame (see
## update), so the trail has no gaps at any frame rate.
func _rocket_trail() -> CPUParticles3D:
	var puff := SphereMesh.new()
	puff.radius = 0.08
	puff.height = 0.16
	puff.radial_segments = 8
	puff.rings = 4
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	puff.material = mat
	var trail := CPUParticles3D.new()
	trail.name = "Trail"
	trail.mesh = puff
	trail.emitting = false
	trail.amount = 90
	trail.lifetime = 0.7
	trail.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	trail.emission_box_extents = Vector3(0.03, 0.03, 0.05)
	trail.spread = 180.0
	trail.initial_velocity_min = 0.1
	trail.initial_velocity_max = 0.4
	trail.gravity = Vector3(0, 0.5, 0)
	var grow := Curve.new()
	grow.max_value = 2.5
	grow.add_point(Vector2(0.0, 1.0))
	grow.add_point(Vector2(1.0, 2.5))
	trail.scale_amount_curve = grow
	var ramp := Gradient.new()
	ramp.set_color(0, Color(0.9, 0.85, 0.8, 0.7))
	ramp.set_color(1, Color(0.6, 0.6, 0.6, 0.0))
	trail.color_ramp = ramp
	return trail
