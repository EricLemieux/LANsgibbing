extends Node3D
## One-off effects: tracers, explosions, blood, gibs and sparks. Each one
## builds its own nodes under this one, which sits at the origin, and frees
## them when it's over. Bullet holes are the exception: they stay until
## MAX_DECALS newer ones replace them or clear_decals(). Nothing here knows
## about the game's state.

const P := preload("res://net/protocol.gd")
const BLOOD := Color(0.5, 0.0, 0.02)
const GIB := Color(0.65, 0.2, 0.22)
const EYE_WHITE := Color(0.92, 0.9, 0.85)
const PUPIL := Color(0.05, 0.05, 0.08)
## A rocket's blast next to a vehicle's: its fireball reaches about
## P.SPLASH_RADIUS.
const ROCKET_BLAST_SIZE := 0.6
const VEHICLE_BLAST_SIZE := 1.6
## Bullet holes are DECAL_SIZE metre squares DECAL_LIFT off the wall (so
## they don't flicker into it), and only the newest MAX_DECALS stay.
const DECAL_SIZE := 0.06
const DECAL_LIFT := 0.003
const MAX_DECALS := 200
const DECAL_COLOUR := Color(0.06, 0.05, 0.05)

## Emitted by explode(), so the camera can shake for blasts nearby.
signal exploded(at: Vector3, size: float)

## How much blood and gibs to throw, times the usual: 0 is none.
var gore := 1.0
var _decals: Array[MeshInstance3D] = []
var _decal_mesh: QuadMesh


## A bright streak `length` long that flies from `from` to `to` at `speed`
## (m/s), so it's clear which way the shot went. It grows out of `from` and
## shrinks into `to` rather than poking past either end.
func tracer(from: Vector3, to: Vector3, color: Color, speed: float, length: float) -> void:
	var dist := from.distance_to(to)
	if dist < 0.01:
		return
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.albedo_color = color
	var box := BoxMesh.new()
	box.size = Vector3(0.045, 0.045, 1.0)
	box.material = mat
	var streak := MeshInstance3D.new()
	streak.mesh = box
	streak.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var node := Node3D.new()
	add_child(node)
	node.look_at_from_position(from, to, Vector3.UP if absf((to - from).normalized().y) < 0.99 else Vector3.RIGHT)
	node.add_child(streak)
	streak.visible = false
	# `head` is how far along the path the front of the streak is; -Z is forward.
	var place := func(head: float) -> void:
		var front := minf(head, dist)
		var back := clampf(head - length, 0.0, dist)
		streak.visible = front - back > 0.001
		streak.scale = Vector3(1, 1, maxf(front - back, 0.001))
		streak.position = Vector3(0, 0, -(front + back) * 0.5)
	var tween := create_tween()
	tween.tween_method(place, 0.0, dist + length, (dist + length) / speed)
	tween.tween_callback(node.queue_free)


## A fireball, smoke and flying bits, lit by a flash. `size` 1 is a
## vehicle's; smaller ones throw fewer things less far. From size 1 up the
## puffs grow too and a column of smoke hangs over it.
func explode(at: Vector3, size := 1.0) -> void:
	var node := Node3D.new()
	node.position = at
	add_child(node)

	var puff := SphereMesh.new()
	puff.radius = 0.6
	puff.height = 1.2
	puff.radial_segments = 8
	puff.rings = 4
	var puff_mat := StandardMaterial3D.new()
	puff_mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	puff_mat.vertex_color_use_as_albedo = true
	puff_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	puff.material = puff_mat
	var fire := CPUParticles3D.new()
	fire.mesh = puff
	fire.amount = int(80 * size)
	fire.lifetime = 1.2
	fire.one_shot = true
	fire.explosiveness = 1.0
	fire.direction = Vector3.UP
	fire.spread = 180.0
	fire.initial_velocity_min = 4.0 * size
	fire.initial_velocity_max = 12.0 * size
	fire.damping_min = 4.0
	fire.damping_max = 6.0
	# Hot gas rises.
	fire.gravity = Vector3(0, 2.0, 0)
	fire.scale_amount_min = 0.8 * maxf(size, 1.0)
	fire.scale_amount_max = 2.4 * maxf(size, 1.0)
	var ramp := Gradient.new()
	ramp.set_color(0, Color(1.0, 0.95, 0.6))
	ramp.set_color(1, Color(0.12, 0.12, 0.12, 0.0))
	ramp.add_point(0.2, Color(1.0, 0.55, 0.1))
	ramp.add_point(0.5, Color(0.35, 0.33, 0.32, 0.8))
	fire.color_ramp = ramp
	node.add_child(fire)

	var bit := BoxMesh.new()
	bit.size = Vector3.ONE * 0.22
	var bit_mat := StandardMaterial3D.new()
	bit_mat.albedo_color = Color(0.15, 0.15, 0.15)
	bit.material = bit_mat
	var debris := CPUParticles3D.new()
	debris.mesh = bit
	debris.amount = int(28 * size)
	debris.lifetime = 1.6
	debris.one_shot = true
	debris.explosiveness = 1.0
	debris.direction = Vector3.UP
	debris.spread = 70.0
	debris.initial_velocity_min = 6.0 * size
	debris.initial_velocity_max = 13.0 * size
	debris.gravity = Vector3(0, -P.GRAVITY, 0)
	debris.angular_velocity_min = -720.0
	debris.angular_velocity_max = 720.0
	node.add_child(debris)

	var flash := OmniLight3D.new()
	flash.light_color = Color(1.0, 0.6, 0.25)
	flash.light_energy = 8.0 * size
	flash.omni_range = 14.0 * size
	flash.position.y = 1.0 * size
	node.add_child(flash)
	create_tween().tween_property(flash, "light_energy", 0.0, 0.6 * maxf(size, 1.0))

	fire.emitting = true
	debris.emitting = true
	var seconds := 2.5
	if size >= 1.0:
		var smoke := _smoke_column(size)
		node.add_child(smoke)
		smoke.emitting = true
		seconds = smoke.lifetime * 2.0
	get_tree().create_timer(seconds).timeout.connect(node.queue_free)
	exploded.emit(at, size)


## Dark smoke that keeps rising from a big explosion for a few seconds,
## spreading out and thinning as it goes.
func _smoke_column(size: float) -> CPUParticles3D:
	var puff := SphereMesh.new()
	puff.radius = 0.5
	puff.height = 1.0
	puff.radial_segments = 8
	puff.rings = 4
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	puff.material = mat
	var smoke := CPUParticles3D.new()
	smoke.mesh = puff
	smoke.amount = int(30 * size)
	smoke.lifetime = 3.0
	smoke.one_shot = true
	# Half of it comes at once, the rest trickles out after.
	smoke.explosiveness = 0.5
	smoke.emission_shape = CPUParticles3D.EMISSION_SHAPE_SPHERE
	smoke.emission_sphere_radius = 0.8 * size
	smoke.direction = Vector3.UP
	smoke.spread = 20.0
	smoke.initial_velocity_min = 1.5
	smoke.initial_velocity_max = 3.0
	smoke.gravity = Vector3(0, 0.5, 0)
	var grow := Curve.new()
	grow.max_value = 4.0
	grow.add_point(Vector2(0.0, 1.0))
	grow.add_point(Vector2(1.0, 4.0))
	smoke.scale_amount_curve = grow
	var ramp := Gradient.new()
	ramp.set_color(0, Color(0.1, 0.1, 0.1, 0.0))
	ramp.set_color(1, Color(0.3, 0.3, 0.3, 0.0))
	ramp.add_point(0.1, Color(0.12, 0.12, 0.12, 0.85))
	ramp.add_point(0.6, Color(0.22, 0.22, 0.22, 0.5))
	smoke.color_ramp = ramp
	return smoke


## Blood from a hit at `at`, most of it carried on `along` the shot and a
## little splashing back toward the shooter.
func bleed(at: Vector3, along: Vector3) -> void:
	if gore <= 0.0:
		return
	_play(at, 1.0, [
		_chunks(BLOOD, _gory(14), 0.06, along, 30.0, Vector2(1.5, 4.5), 0.5),
		_chunks(BLOOD, _gory(6), 0.05, -along, 45.0, Vector2(1.0, 2.5), 0.4),
	])


## Sparks off a wall (or vehicle) a shot stopped at `at`, flying `along`
## the shot, bouncing back toward the shooter.
func spark(at: Vector3, along: Vector3) -> void:
	var sparks := _chunks(Color.WHITE, 10, 0.02, -along, 70.0, Vector2(2.0, 6.0), 0.3)
	# Thin streaks that point the way they fly.
	var streak: BoxMesh = sparks.mesh
	streak.size = Vector3(0.015, 0.09, 0.015)
	sparks.particle_flag_align_y = true
	var mat: StandardMaterial3D = streak.material
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	var ramp := Gradient.new()
	ramp.set_color(0, Color(1.0, 0.95, 0.7))
	ramp.set_color(1, Color(1.0, 0.4, 0.05))
	sparks.color_ramp = ramp
	# Out of the wall, so they don't start inside it.
	_play(at - along * 0.03, 0.4, [sparks])


## Leaves a bullet hole at `at` on a wall facing `normal`.
func decal(at: Vector3, normal: Vector3) -> void:
	if _decal_mesh == null:
		_decal_mesh = QuadMesh.new()
		_decal_mesh.size = Vector2.ONE * DECAL_SIZE
		var mat := StandardMaterial3D.new()
		mat.albedo_color = DECAL_COLOUR
		mat.roughness = 1.0
		_decal_mesh.material = mat
	var hole: MeshInstance3D
	if _decals.size() >= MAX_DECALS:
		hole = _decals.pop_front()
	else:
		hole = MeshInstance3D.new()
		hole.mesh = _decal_mesh
		hole.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(hole)
	_decals.append(hole)
	# A quad faces +Z; turn it to face out of the wall, at a random spin.
	var up := Vector3.UP if absf(normal.y) < 0.99 else Vector3.RIGHT
	var basis := Basis.looking_at(-normal, up).rotated(normal, randf() * TAU)
	hole.transform = Transform3D(basis, at + normal * DECAL_LIFT)


## Removes every bullet hole, for a new map.
func clear_decals() -> void:
	for hole in _decals:
		hole.queue_free()
	_decals.clear()


## Gibs for a player killed standing at `pos`: sprays and a mist of blood,
## chunks thrown up from their whole body, some in their colour, and their
## eyes out of their head.
func gib(pos: Vector3, colour: Color) -> void:
	if gore <= 0.0:
		return
	var spray := _chunks(BLOOD, 96, 0.07, Vector3.UP, 180.0, Vector2(2.0, 6.0), 0.9)
	var gush := _chunks(BLOOD, 30, 0.11, Vector3.UP, 50.0, Vector2(4.0, 9.0), 1.1)
	var meat := _chunks(GIB, 12, 0.16, Vector3.UP, 60.0, Vector2(3.0, 7.0), 1.0)
	var cloth := _chunks(colour, 8, 0.14, Vector3.UP, 60.0, Vector2(3.0, 7.0), 1.0)
	for p in [gush, meat, cloth]:
		p.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
		p.emission_box_extents = Vector3(P.BODY_HALF_WIDTH, P.BODY_HEIGHT / 2, P.BODY_HALF_DEPTH)
	var eyes := _eyes()
	eyes.position.y = P.PLAYER_HEIGHT - P.HEAD_RADIUS - P.BODY_HEIGHT / 2
	var mist := _blood_mist()
	for p in [spray, gush, mist, meat]:
		p.amount = _gory(p.amount)
	_play(pos + Vector3.UP * P.BODY_HEIGHT / 2, 2.0, [spray, gush, mist, meat, cloth, eyes])


## `amount` particles scaled by `gore`, at least one.
func _gory(amount: int) -> int:
	return maxi(roundi(amount * gore), 1)


## A red cloud that bursts out of a gibbed body and hangs for a moment.
func _blood_mist() -> CPUParticles3D:
	var puff := SphereMesh.new()
	puff.radius = 0.25
	puff.height = 0.5
	puff.radial_segments = 8
	puff.rings = 4
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	puff.material = mat
	var mist := CPUParticles3D.new()
	mist.mesh = puff
	mist.amount = 12
	mist.lifetime = 0.9
	mist.one_shot = true
	mist.explosiveness = 1.0
	mist.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	mist.emission_box_extents = Vector3(P.BODY_HALF_WIDTH, P.BODY_HEIGHT / 2, P.BODY_HALF_DEPTH)
	mist.spread = 180.0
	mist.initial_velocity_min = 1.0
	mist.initial_velocity_max = 3.0
	mist.damping_min = 3.0
	mist.damping_max = 5.0
	mist.gravity = Vector3(0, -1.0, 0)
	var grow := Curve.new()
	grow.max_value = 2.5
	grow.add_point(Vector2(0.0, 1.0))
	grow.add_point(Vector2(1.0, 2.5))
	mist.scale_amount_curve = grow
	var ramp := Gradient.new()
	# Unshaded, so darker than BLOOD to look the same.
	ramp.set_color(0, Color(BLOOD.darkened(0.3), 0.5))
	ramp.set_color(1, Color(BLOOD.darkened(0.5), 0.0))
	mist.color_ramp = ramp
	return mist


## A pair of eyeballs, pupils and all, popping out of a gibbed head and
## tumbling away.
func _eyes() -> CPUParticles3D:
	var white := SphereMesh.new()
	white.radius = 0.07
	white.height = 0.14
	white.radial_segments = 12
	white.rings = 6
	var pupil := SphereMesh.new()
	pupil.radius = 0.035
	pupil.height = 0.07
	pupil.radial_segments = 8
	pupil.rings = 4
	var pupil_arrays := pupil.get_mesh_arrays()
	var verts: PackedVector3Array = pupil_arrays[Mesh.ARRAY_VERTEX]
	for i in verts.size():
		verts[i].z -= 0.045
	pupil_arrays[Mesh.ARRAY_VERTEX] = verts
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, white.get_mesh_arrays())
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, pupil_arrays)
	var white_mat := StandardMaterial3D.new()
	white_mat.albedo_color = EYE_WHITE
	white_mat.roughness = 0.3
	mesh.surface_set_material(0, white_mat)
	var pupil_mat := StandardMaterial3D.new()
	pupil_mat.albedo_color = PUPIL
	mesh.surface_set_material(1, pupil_mat)
	var eyes := _chunks(EYE_WHITE, 2, 0.14, Vector3.UP, 30.0, Vector2(3.0, 6.0), 1.8)
	eyes.mesh = mesh
	eyes.emission_shape = CPUParticles3D.EMISSION_SHAPE_BOX
	eyes.emission_box_extents = Vector3(0.08, 0.02, 0.02)
	eyes.scale_amount_min = 1.0
	eyes.scale_amount_max = 1.0
	eyes.angular_velocity_min = -540.0
	eyes.angular_velocity_max = 540.0
	return eyes


## A one-shot burst of `amount` cubes `size` across, thrown along
## `direction` within `spread` degrees at `speed` m/s (min, max), falling
## and then shrinking away by the end of `lifetime` seconds.
func _chunks(colour: Color, amount: int, size: float, direction: Vector3, spread: float, speed: Vector2, lifetime: float) -> CPUParticles3D:
	var cube := BoxMesh.new()
	cube.size = Vector3.ONE * size
	var mat := StandardMaterial3D.new()
	mat.albedo_color = colour
	cube.material = mat
	var p := CPUParticles3D.new()
	p.mesh = cube
	p.amount = amount
	p.lifetime = lifetime
	p.one_shot = true
	p.explosiveness = 1.0
	p.direction = direction
	p.spread = spread
	p.initial_velocity_min = speed.x
	p.initial_velocity_max = speed.y
	p.gravity = Vector3(0, -P.GRAVITY, 0)
	p.scale_amount_min = 0.5
	p.scale_amount_max = 1.5
	var shrink := Curve.new()
	shrink.add_point(Vector2(0.0, 1.0))
	shrink.add_point(Vector2(0.6, 1.0))
	shrink.add_point(Vector2(1.0, 0.0))
	p.scale_amount_curve = shrink
	return p


## Starts one-shot `emitters` at `at` and frees them after `seconds`.
func _play(at: Vector3, seconds: float, emitters: Array) -> void:
	var node := Node3D.new()
	node.position = at
	add_child(node)
	for e in emitters:
		node.add_child(e)
		e.emitting = true
	get_tree().create_timer(seconds).timeout.connect(node.queue_free)
