extends RefCounted
## Builds what the game draws out of boxes and balls: players, guns,
## vehicles, health packs and the map's checker materials. Each function
## returns new nodes for the caller to place; nothing here keeps state.

const P := preload("res://net/protocol.gd")
## How each weapon looks: a box `size` across, up and along the barrel, its
## colour, and its tracer's colour and how long that lasts. Rockets draw
## themselves instead of a tracer. `recoil` is how hard it kicks, from 0 to
## 1 (see camera_rig.gd's RECOIL_KICK).
const WEAPON_LOOKS := {
	P.WEAPON_PISTOL: {"size": Vector3(0.07, 0.14, 0.28), "colour": Color(0.25, 0.25, 0.28), "tracer": Color(1.0, 0.85, 0.4), "tracer_seconds": 0.12, "recoil": 0.6},
	P.WEAPON_RIFLE: {"size": Vector3(0.08, 0.14, 0.75), "colour": Color(0.3, 0.38, 0.22), "tracer": Color(1.0, 0.6, 0.25), "tracer_seconds": 0.12, "recoil": 0.4},
	P.WEAPON_SNIPER: {"size": Vector3(0.07, 0.12, 1.15), "colour": Color(0.2, 0.25, 0.42), "tracer": Color(0.55, 0.9, 1.0), "tracer_seconds": 0.5, "recoil": 1.0},
	P.WEAPON_ROCKET: {"size": Vector3(0.16, 0.16, 0.95), "colour": Color(0.4, 0.33, 0.2), "recoil": 0.9},
}
## A gun's grip is this far from the back of its box.
const GRIP_BACK := 0.08
const TYRE_WIDTH := 0.3
## Space between a tyre's inner face and the side of the car's body.
const TYRE_GAP := 0.03
const HEALTH_PACK_RED := Color(0.9, 0.05, 0.05)
## A health pack's plus is this deep. Its arms are as wide as the pack's box.
const HEALTH_PACK_DEPTH := 0.12
## A player's legs: boxes this long, wide and deep, hanging from hips this
## far either side of the middle. They fill the bottom of the body hitbox,
## the part crouching takes off.
const LEG_LENGTH := P.CROUCH_DROP
const LEG_SIZE := Vector3(0.2, LEG_LENGTH, 0.2)
const HIP_OFFSET := 0.15
## Legs swing through one full step cycle (left then right) every STRIDE
## metres walked, up to LEG_SWING radians either way at MOVE_SPEED and
## further sprinting.
const STRIDE := 1.8
const LEG_SWING := 0.6
## Sprinting, everything above the hips leans P.SPRINT_LEAN forward, as the
## hitboxes do, and two stick arms, ARM_SIZE, trail SPRINT_ARMS radians back
## from hanging straight down. The lean eases in and out at LEAN_EASE per
## second; the hitboxes lean at once.
const SPRINT_ARMS := 1.4
const ARM_SIZE := Vector3(0.06, 0.6, 0.06)
const LEAN_EASE := 8.0
## How fast the swing grows or settles, per second.
const LEG_EASE := 10.0
## A map box with no colour of its own is a checker of this and a lighter
## brown.
const BOX_COLOUR := Color(0.55, 0.45, 0.35)


## A colour as the protocol sends it, 0xRRGGBB.
static func colour(rgb_value: int) -> Color:
	return Color.hex((rgb_value << 8) | 0xff)


## The other way: a Color as 0xRRGGBB.
static func rgb(c: Color) -> int:
	return (c.r8 << 16) | (c.g8 << 8) | c.b8


## A gun: an empty node at the grip with a box running forward (-Z) from
## it. Hidden until show_gun gives it a weapon.
static func gun() -> Node3D:
	var grip := Node3D.new()
	var mesh := MeshInstance3D.new()
	mesh.name = "Mesh"
	mesh.mesh = BoxMesh.new()
	mesh.material_override = StandardMaterial3D.new()
	mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	grip.add_child(mesh)
	grip.set_meta("weapon", P.WEAPON_NONE)
	grip.visible = false
	return grip


## Shapes a gun from gun() as `weapon`, or hides it for P.WEAPON_NONE.
## `centred` turns it about its middle rather than the grip.
static func show_gun(grip: Node3D, weapon: int, centred := false) -> void:
	grip.visible = weapon != P.WEAPON_NONE
	if not grip.visible or grip.get_meta("weapon") == weapon:
		return
	grip.set_meta("weapon", weapon)
	var look: Dictionary = WEAPON_LOOKS[weapon]
	var mesh: MeshInstance3D = grip.get_node("Mesh")
	mesh.mesh.size = look.size
	mesh.position.z = 0.0 if centred else GRIP_BACK - look.size.z / 2
	mesh.material_override.albedo_color = look.colour


## Colours a player(): the body and arms in the player's colour, the head a
## bit lighter and the legs a bit darker.
static func paint(model: Node3D, colour: Color) -> void:
	model.get_node("Upper/Body").material_override.albedo_color = colour
	model.get_node("Upper/Head").material_override.albedo_color = colour.lightened(0.35)
	for arm in ["LeftArm", "RightArm"]:
		model.get_node("Upper/%s/Mesh" % arm).material_override.albedo_color = colour
	for leg in ["LeftLeg", "RightLeg"]:
		model.get_node(leg + "/Mesh").material_override.albedo_color = colour.darkened(0.35)


## A player: a ball head ("Upper/Head") and a box body ("Upper/Body") on two
## legs ("LeftLeg", "RightLeg"), together filling the server's hitboxes,
## with eyes, a name tag ("Label"), a gun ("Upper/Gun") and arms for
## sprinting that are only drawn. Everything above the hips hangs off
## "Upper", which pose() leans and lowers. The legs are only drawn too:
## shots still hit the whole body box, and the legs swing out of it as
## swing_legs() walks them. Unpainted until paint().
static func player() -> Node3D:
	var root := Node3D.new()
	var upper := Node3D.new()
	upper.name = "Upper"
	upper.position.y = LEG_LENGTH
	root.add_child(upper)

	var body := MeshInstance3D.new()
	body.name = "Body"
	var body_box := BoxMesh.new()
	body_box.size = Vector3(P.BODY_HALF_WIDTH * 2, P.BODY_HEIGHT - LEG_LENGTH, P.BODY_HALF_DEPTH * 2)
	body.mesh = body_box
	body.position.y = (P.BODY_HEIGHT - LEG_LENGTH) / 2
	body.material_override = StandardMaterial3D.new()
	upper.add_child(body)

	# Each arm turns about its shoulder, at the top. Hidden until sprinting.
	var arm_box := BoxMesh.new()
	arm_box.size = ARM_SIZE
	var sleeves := StandardMaterial3D.new()
	for side in [["LeftArm", -1.0], ["RightArm", 1.0]]:
		var shoulder := Node3D.new()
		shoulder.name = side[0]
		shoulder.position = Vector3(side[1] * (P.BODY_HALF_WIDTH + ARM_SIZE.x / 2), P.BODY_HEIGHT - LEG_LENGTH - 0.05, 0.0)
		shoulder.visible = false
		var arm := MeshInstance3D.new()
		arm.name = "Mesh"
		arm.mesh = arm_box
		arm.material_override = sleeves
		arm.position.y = -ARM_SIZE.y / 2
		shoulder.add_child(arm)
		upper.add_child(shoulder)

	# Each leg turns about its hip, at the top.
	var leg_box := BoxMesh.new()
	leg_box.size = LEG_SIZE
	var trousers := StandardMaterial3D.new()
	for side in [["LeftLeg", -HIP_OFFSET], ["RightLeg", HIP_OFFSET]]:
		var hip := Node3D.new()
		hip.name = side[0]
		hip.position = Vector3(side[1], LEG_LENGTH, 0.0)
		var leg := MeshInstance3D.new()
		leg.name = "Mesh"
		leg.mesh = leg_box
		leg.material_override = trousers
		leg.position.y = -LEG_LENGTH / 2
		hip.add_child(leg)
		root.add_child(hip)
	root.set_meta("stride", 0.0)
	root.set_meta("swing", 0.0)

	var head := MeshInstance3D.new()
	head.name = "Head"
	var ball := SphereMesh.new()
	ball.radius = P.HEAD_RADIUS
	ball.height = P.HEAD_RADIUS * 2
	head.mesh = ball
	head.position.y = P.PLAYER_HEIGHT - P.HEAD_RADIUS - LEG_LENGTH
	head.material_override = StandardMaterial3D.new()
	upper.add_child(head)

	# White eyes so you can see which way remote players face (-Z). Drawn
	# only, never hit.
	var eye_ball := SphereMesh.new()
	eye_ball.radius = 0.05
	eye_ball.height = 0.1
	var eye_white := StandardMaterial3D.new()
	eye_white.albedo_color = Color.WHITE
	for x in [-0.085, 0.085]:
		var eye := MeshInstance3D.new()
		eye.mesh = eye_ball
		eye.material_override = eye_white
		eye.position = head.position + Vector3(x, 0.08, -0.155)
		upper.add_child(eye)

	var label := Label3D.new()
	label.name = "Label"
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.position.y = P.PLAYER_HEIGHT + 0.3
	root.add_child(label)

	# In the right hand, pointing where they face.
	var held := gun()
	held.name = "Gun"
	held.position = Vector3(P.BODY_HALF_WIDTH + 0.05, 1.15 - LEG_LENGTH, -P.BODY_HALF_DEPTH)
	upper.add_child(held)
	return root


## Swings a player()'s legs for `moved`, how far it went this frame, `delta`
## seconds long: by the distance along the ground, as far as its speed. A
## jump of more than a metre (a respawn) doesn't count as walking.
static func swing_legs(model: Node3D, moved: Vector3, delta: float) -> void:
	var walked := Vector2(moved.x, moved.z).length()
	if walked > 1.0:
		walked = 0.0
	var stride: float = fmod(model.get_meta("stride") + walked / STRIDE * TAU, TAU)
	var speed := walked / delta if delta > 0.0 else 0.0
	var target := minf(speed / P.MOVE_SPEED, P.SPRINT_SPEED / P.MOVE_SPEED) * LEG_SWING
	var swing: float = lerpf(model.get_meta("swing"), target, minf(LEG_EASE * delta, 1.0))
	model.set_meta("stride", stride)
	model.set_meta("swing", swing)
	model.get_node("LeftLeg").rotation.x = sin(stride) * swing
	model.get_node("RightLeg").rotation.x = -sin(stride) * swing


## Stands a player() as the server has them: crouched, the legs go and the
## rest drops to the floor, the way the hitboxes do; sprinting, it leans
## forward with its arms trailing behind, easing in over `delta` seconds.
static func pose(model: Node3D, sprinting: bool, crouched: bool, delta: float) -> void:
	var lean: float = move_toward(model.get_meta("lean", 0.0), 1.0 if sprinting else 0.0, LEAN_EASE * delta)
	model.set_meta("lean", lean)
	var upper: Node3D = model.get_node("Upper")
	upper.position.y = LEG_LENGTH - (P.CROUCH_DROP if crouched else 0.0)
	upper.rotation.x = -P.SPRINT_LEAN * lean
	for leg in ["LeftLeg", "RightLeg"]:
		model.get_node(leg).visible = not crouched
	for arm in ["LeftArm", "RightArm"]:
		var shoulder: Node3D = upper.get_node(arm)
		shoulder.visible = lean > 0.0
		shoulder.rotation.x = -SPRINT_ARMS * lean
	model.get_node("Label").position.y = P.PLAYER_HEIGHT + 0.3 - (P.CROUCH_DROP if crouched else 0.0)


## A vehicle of `kind`: its boxes from P.VEHICLES, matching what shots
## hit, with the body painted, the cabin glazed, and wheels and lights for
## show. Its "paint" meta is the body's material, and "Label" is a tag for
## who's inside.
static func vehicle(kind: int) -> Node3D:
	var stats: Dictionary = P.VEHICLES[kind]
	var root := Node3D.new()
	var body_paint := StandardMaterial3D.new()
	var glass := StandardMaterial3D.new()
	glass.albedo_color = Color(0.12, 0.15, 0.2)
	glass.roughness = 0.15
	var rubber := StandardMaterial3D.new()
	rubber.albedo_color = Color(0.07, 0.07, 0.07)
	var body: Array = stats.boxes[0]
	var cabin: Array = stats.boxes[1]
	root.add_child(box(body[0], body[1] * 2, body_paint))
	root.add_child(box(cabin[0], cabin[1] * 2, glass))
	# A roof over the glass, in the paint.
	var roof := Vector3(cabin[1].x * 2 + 0.04, 0.08, cabin[1].z * 2 + 0.04)
	root.add_child(box(cabin[0] + Vector3.UP * cabin[1].y, roof, body_paint))
	var lamp := StandardMaterial3D.new()
	lamp.albedo_color = Color(1.0, 0.95, 0.75)
	lamp.emission_enabled = true
	lamp.emission = Color(1.0, 0.9, 0.6)
	var tail := StandardMaterial3D.new()
	tail.albedo_color = Color(0.8, 0.05, 0.05)
	var front: float = body[0].z - body[1].z
	var back: float = body[0].z + body[1].z
	for side in [-1.0, 1.0]:
		var x: float = side * (body[1].x - 0.3)
		root.add_child(box(Vector3(x, 0.1, front), Vector3(0.3, 0.14, 0.04), lamp))
		root.add_child(box(Vector3(x, 0.1, back), Vector3(0.3, 0.12, 0.04), tail))
	for w in stats.wheels:
		var tyre := CylinderMesh.new()
		tyre.top_radius = stats.wheel_radius
		tyre.bottom_radius = stats.wheel_radius
		tyre.height = TYRE_WIDTH
		tyre.radial_segments = 10
		tyre.rings = 1
		var wheel := MeshInstance3D.new()
		wheel.mesh = tyre
		wheel.material_override = rubber
		# Just outside the body's side, so the two don't cut through each other.
		wheel.position = Vector3(signf(w.x) * (body[1].x + TYRE_GAP + TYRE_WIDTH / 2), w.y, w.z)
		wheel.rotation.z = PI / 2
		root.add_child(wheel)
	var label := Label3D.new()
	label.name = "Label"
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.position.y = cabin[0].y + cabin[1].y + 0.5
	root.add_child(label)
	root.set_meta("paint", body_paint)
	return root


## A box `size` across, centred at `centre`.
static func box(centre: Vector3, size: Vector3, material: Material) -> MeshInstance3D:
	var mesh := BoxMesh.new()
	mesh.size = size
	var node := MeshInstance3D.new()
	node.mesh = mesh
	node.position = centre
	node.material_override = material
	return node


## A health pack: a red plus of two bars, as wide as the pack's box and
## as high as its top, turning about the node's Y axis inside the box.
## tools/health_pack.gd shows the same plus in the editor; change both.
static func health_pack() -> Node3D:
	var node := Node3D.new()
	var mat := StandardMaterial3D.new()
	mat.albedo_color = HEALTH_PACK_RED
	# Lit a little from inside, so it reads as red in the shade too.
	mat.emission_enabled = true
	mat.emission = HEALTH_PACK_RED
	mat.emission_energy_multiplier = 0.4
	var arm := P.HEALTH_PACK_HALF_WIDTH * 2
	for size in [Vector3(arm, arm / 3, HEALTH_PACK_DEPTH), Vector3(arm / 3, arm, HEALTH_PACK_DEPTH)]:
		var mesh := BoxMesh.new()
		mesh.size = size
		var bar := MeshInstance3D.new()
		bar.mesh = mesh
		bar.material_override = mat
		bar.position.y = P.HEALTH_PACK_HEIGHT - arm / 2
		node.add_child(bar)
	return node


## A map box's material: solid `colour`, or the default brown checker if
## `colour` is transparent (a box with none of its own).
static func box_material(colour: Color) -> StandardMaterial3D:
	if colour.a == 0:
		return checker(BOX_COLOUR, Color(0.65, 0.55, 0.42))
	var mat := StandardMaterial3D.new()
	mat.albedo_color = colour
	return mat


## World-space triplanar checker with 1 m squares, so scale reads the same
## on the floor and on every box.
static func checker(dark: Color, light: Color) -> StandardMaterial3D:
	var img := Image.create(2, 2, false, Image.FORMAT_RGB8)
	img.fill(dark)
	img.set_pixel(0, 0, light)
	img.set_pixel(1, 1, light)
	var mat := StandardMaterial3D.new()
	mat.albedo_texture = ImageTexture.create_from_image(img)
	mat.texture_filter = BaseMaterial3D.TEXTURE_FILTER_NEAREST
	mat.uv1_triplanar = true
	mat.uv1_world_triplanar = true
	mat.uv1_scale = Vector3.ONE * 0.5
	return mat
