extends RefCounted
## Builds what the game draws out of boxes and balls: players, guns,
## grenades, vehicles, health packs, barrels and the map's checker materials. Each function
## returns new nodes for the caller to place; nothing here keeps state.

const P := preload("res://net/protocol.gd")
## How each weapon looks apart from its model: its tracer's colour, speed
## (m/s) and length (m), and how hard it kicks, from 0 to 1 (see camera_rig.gd's
## RECOIL_KICK). Rockets draw themselves instead of a tracer. Aiming down the
## sights narrows the view to `zoom_fov` degrees; a weapon with a `scope_fov`
## then goes on into its scope, down to that (see camera_rig.gd).
const WEAPON_LOOKS := {
    P.WEAPON_PISTOL: {"tracer": Color(1.0, 0.85, 0.4), "tracer_speed": 180.0, "tracer_length": 1.5, "recoil": 0.6, "zoom_fov": 55.0},
    P.WEAPON_RIFLE: {"tracer": Color(1.0, 0.6, 0.25), "tracer_speed": 220.0, "tracer_length": 2.0, "recoil": 0.4, "zoom_fov": 40.0},
    P.WEAPON_SNIPER: {"tracer": Color(0.55, 0.9, 1.0), "tracer_speed": 350.0, "tracer_length": 4.0, "recoil": 1.0,
        "zoom_fov": 40.0, "scope_fov": 10.0},
    P.WEAPON_ROCKET: {"recoil": 0.9, "zoom_fov": 50.0},
    P.WEAPON_SHOTGUN: {"tracer": Color(1.0, 0.75, 0.5), "tracer_speed": 160.0, "tracer_length": 0.8, "recoil": 0.9, "zoom_fov": 60.0},
}
## Each weapon's model is models/NAME.glb (NAME from P.WEAPONS), exported from
## models_src/NAME.blend by `just export-models`. It has the grip at its
## origin and the barrel pointing forward (-Z), with a "Muzzle" node at the
## end of the barrel, a "Sights" node where aiming down the sights looks
## along the top of the gun and a "Support" node where the other hand holds
## it. The right hand holds the grip, HAND below the origin.
const GUN_MODELS := "res://models/%s.glb"
const HAND := Vector3(0.0, -0.07, 0.025)
const TYRE_WIDTH := 0.3
## Space between a tyre's inner face and the side of the car's body.
const TYRE_GAP := 0.03
const HEALTH_PACK_RED := Color(0.9, 0.05, 0.05)
## A health pack's plus is this deep. Its arms are as wide as the pack's box.
const HEALTH_PACK_DEPTH := 0.12
const BARREL_RED := Color(0.7, 0.08, 0.06)
## A grenade: an olive ball this wide with a grey lever down one side and a
## cap on top.
const GRENADE_RADIUS := 0.07
const GRENADE_GREEN := Color(0.3, 0.36, 0.18)
## How tall a capture-the-flag flag's pole is.
const FLAG_HEIGHT := 2.2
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
## from hanging straight down. Otherwise, with a gun out, they reach from
## the shoulders to its grip and Support node. The lean eases in and out at
## LEAN_EASE per second; the hitboxes lean at once.
const SPRINT_ARMS := 1.4
const ARM_SIZE := Vector3(0.1, 0.6, 0.1)
const LEAN_EASE := 8.0
## A player's gun: at the hip, where its grip is from their feet; aiming
## down the sights, where its Sights node is, in front of their right eye.
## It moves between them in ADS_SECONDS.
const HIP_GRIP := Vector3(P.BODY_HALF_WIDTH, 1.15, -P.BODY_HALF_DEPTH - 0.15)
const ADS_SIGHTS := Vector3(0.085, P.EYE_HEIGHT, -0.3)
const ADS_SECONDS := 0.12
## Reloading, a gun drops RELOAD_LOWER metres and turns RELOAD_TILT radians
## (pitch, yaw, roll) to show its side, easing in over the first fifth of
## the reload and back over the last (reload_dip). Between RELOAD_FETCH's
## two fractions of the way through, the other hand leaves it for
## RELOAD_POUCH, at the left hip in "Upper", and comes back with the rounds.
const RELOAD_LOWER := 0.12
const RELOAD_TILT := Vector3(0.35, 0.25, 0.7)
const RELOAD_FETCH := Vector2(0.2, 0.7)
const RELOAD_POUCH := Vector3(-0.22, 0.1, -0.05)
## A throw takes THROW_SECONDS. The other hand swings from THROW_WIND (from
## its shoulder: up and behind) out to THROW_REACH in front over the first
## THROW_RELEASE of it, holding a grenade for the first THROW_LETGO, then
## goes back to the gun. The grenade really leaves on the tick of the
## throw, so the swing is all follow-through.
const THROW_SECONDS := 0.5
const THROW_RELEASE := 0.3
const THROW_LETGO := 0.12
const THROW_WIND := Vector3(-0.1, 0.3, 0.3)
const THROW_REACH := Vector3(0.15, 0.1, -0.55)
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


## Each weapon's model as loaded by _gun_model, by weapon.
static var _gun_models := {}


## A gun: an empty node at the grip for show_gun to put a weapon's model
## in. Hidden until show_gun gives it a weapon.
static func gun() -> Node3D:
    var grip := Node3D.new()
    grip.set_meta("weapon", P.WEAPON_NONE)
    grip.visible = false
    return grip


## Shows `weapon`'s model in a gun from gun(), or hides it for
## P.WEAPON_NONE. `centred` turns it about its middle rather than the grip.
## A grenade, which has no model file and is never held, is a grenade().
static func show_gun(grip: Node3D, weapon: int, centred := false) -> void:
    grip.visible = weapon != P.WEAPON_NONE
    if not grip.visible or grip.get_meta("weapon") == weapon:
        return
    grip.set_meta("weapon", weapon)
    var old := grip.get_node_or_null("Model")
    if old != null:
        grip.remove_child(old)
        old.queue_free()
    var model: Node3D
    if weapon == P.WEAPON_GRENADE:
        # Pads show weapons a little over life size; this one is small.
        model = grenade()
        model.scale = Vector3.ONE * 2.0
    else:
        var loaded := _gun_model(weapon)
        model = loaded.scene.instantiate()
        if centred:
            model.position = -loaded.middle
    model.name = "Model"
    grip.add_child(model)


## A grenade, centred on the node's origin.
static func grenade() -> Node3D:
    var node := Node3D.new()
    var green := StandardMaterial3D.new()
    green.albedo_color = GRENADE_GREEN
    green.roughness = 0.7
    var ball := SphereMesh.new()
    ball.radius = GRENADE_RADIUS
    ball.height = GRENADE_RADIUS * 2
    ball.radial_segments = 12
    ball.rings = 6
    var body := MeshInstance3D.new()
    body.mesh = ball
    body.material_override = green
    node.add_child(body)
    var metal := StandardMaterial3D.new()
    metal.albedo_color = Color(0.55, 0.55, 0.52)
    metal.metallic = 0.6
    var r := GRENADE_RADIUS
    node.add_child(box(Vector3(0, r + 0.012, 0), Vector3(0.04, 0.03, 0.04), metal))
    node.add_child(box(Vector3(0.025, 0.02, 0), Vector3(0.015, r * 2.2, 0.025), metal))
    return node


## The end of `weapon`'s barrel, from its grip.
static func muzzle(weapon: int) -> Vector3:
    return _gun_model(weapon).muzzle


## Where `weapon`'s sights are, from its grip.
static func sights(weapon: int) -> Vector3:
    return _gun_model(weapon).sights


## Where the other hand holds `weapon`, from its grip.
static func support(weapon: int) -> Vector3:
    return _gun_model(weapon).support


## An arm: a box ARM_SIZE across hanging from the node, its shoulder, as a
## child named "Mesh". reach() points it somewhere.
static func arm(material: Material) -> Node3D:
    var shoulder := Node3D.new()
    var mesh := MeshInstance3D.new()
    mesh.name = "Mesh"
    var box := BoxMesh.new()
    box.size = ARM_SIZE
    mesh.mesh = box
    mesh.material_override = material
    mesh.position.y = -ARM_SIZE.y / 2
    shoulder.add_child(mesh)
    return shoulder


## Puts an arm() at `from` in its parent's space and stretches it to reach
## `to`.
static func reach(shoulder: Node3D, from: Vector3, to: Vector3) -> void:
    var length := from.distance_to(to)
    if length < 0.001:
        return
    var y := (from - to) / length
    var x := y.cross(Vector3.BACK)
    x = (x if x.length() > 0.01 else y.cross(Vector3.RIGHT)).normalized()
    shoulder.transform = Transform3D(Basis(x, y, x.cross(y)), from)
    var mesh: Node3D = shoulder.get_node("Mesh")
    mesh.scale.y = length / ARM_SIZE.y
    mesh.position.y = -length / 2


## `weapon`'s model, loaded from GUN_MODELS the first time: {"scene": a
## PackedScene, "muzzle", "sights" and "support": where those nodes
## are, "middle": the middle of its meshes' bounds}. The file is read at run
## time with GLTFDocument rather than imported, so nothing has to run
## Godot's importer first; its .import file keeps the editor from importing
## it, and exports carry it as it is.
static func _gun_model(weapon: int) -> Dictionary:
    if _gun_models.has(weapon):
        return _gun_models[weapon]
    var path: String = GUN_MODELS % P.WEAPONS[weapon].name
    var doc := GLTFDocument.new()
    var state := GLTFState.new()
    var err := doc.append_from_file(path, state)
    if err != OK:
        push_error("can't load %s: %s" % [path, error_string(err)])
        return {"scene": PackedScene.new(), "muzzle": Vector3.ZERO, "sights": Vector3.ZERO, "support": Vector3.ZERO,
            "middle": Vector3.ZERO}
    var root: Node3D = doc.generate_scene(state)
    var bounds := AABB()
    var first := true
    for mesh: MeshInstance3D in root.find_children("*", "MeshInstance3D", true, false):
        mesh.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
        var box := _from_root(mesh) * mesh.get_aabb()
        bounds = box if first else bounds.merge(box)
        first = false
    var loaded := {"scene": PackedScene.new(), "middle": bounds.get_center()}
    for marker in ["Muzzle", "Sights", "Support"]:
        var node: Node3D = root.find_child(marker, true, false)
        loaded[marker.to_lower()] = _from_root(node).origin if node != null else Vector3.ZERO
    loaded.scene.pack(root)
    root.free()
    _gun_models[weapon] = loaded
    return loaded


## Where `node` is in the model it was loaded in, before it's in the tree.
static func _from_root(node: Node3D) -> Transform3D:
    var t := node.transform
    var up := node.get_parent() as Node3D
    while up != null and up.get_parent() != null:
        t = up.transform * t
        up = up.get_parent() as Node3D
    return t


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
## with eyes, a name tag ("Label"), a gun ("Upper/Gun") and arms that are
## only drawn. Everything above the hips hangs off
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

    # Each arm turns about its shoulder, at the top. Hidden until pose().
    var sleeves := StandardMaterial3D.new()
    for side in [["LeftArm", -1.0], ["RightArm", 1.0]]:
        var shoulder := arm(sleeves)
        shoulder.name = side[0]
        shoulder.set_meta("rest", Vector3(side[1] * (P.BODY_HALF_WIDTH + ARM_SIZE.x / 2), P.BODY_HEIGHT - LEG_LENGTH - 0.05, 0.0))
        shoulder.position = shoulder.get_meta("rest")
        shoulder.visible = false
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
    held.position = HIP_GRIP - Vector3.UP * LEG_LENGTH
    upper.add_child(held)

    # In the left hand as it throws. Hidden until pose() throws.
    var nade := grenade()
    nade.name = "Grenade"
    nade.visible = false
    upper.add_child(nade)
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
## forward with its arms trailing behind; `zoomed`, it raises the gun to its
## eye. Both ease in over `delta` seconds. `reload` is how far through a
## reload they are (reload_progress) and `throw` how far through a throw
## (throwing), each -1 for none.
static func pose(model: Node3D, sprinting: bool, crouched: bool, zoomed: bool, delta: float, reload := -1.0, throw := -1.0) -> void:
    var lean: float = move_toward(model.get_meta("lean", 0.0), 1.0 if sprinting else 0.0, LEAN_EASE * delta)
    model.set_meta("lean", lean)
    var upper: Node3D = model.get_node("Upper")
    upper.position.y = LEG_LENGTH - (P.CROUCH_DROP if crouched else 0.0)
    upper.rotation.x = -P.SPRINT_LEAN * lean
    for leg in ["LeftLeg", "RightLeg"]:
        model.get_node(leg).visible = not crouched
    var held: Node3D = upper.get_node("Gun")
    var weapon: int = held.get_meta("weapon") if held.visible else P.WEAPON_NONE
    var ads: float = move_toward(model.get_meta("ads", 0.0), 1.0 if zoomed else 0.0, delta / ADS_SECONDS)
    model.set_meta("ads", ads)
    if weapon != P.WEAPON_NONE:
        var dip := reload_dip(reload)
        held.position = HIP_GRIP.lerp(ADS_SIGHTS - sights(weapon), ads) - Vector3.UP * (LEG_LENGTH + RELOAD_LOWER * dip)
        held.rotation = RELOAD_TILT * dip
    var nade: Node3D = upper.get_node("Grenade")
    nade.visible = throw >= 0.0 and throw < THROW_LETGO
    for side in ["LeftArm", "RightArm"]:
        var shoulder: Node3D = upper.get_node(side)
        var rest: Vector3 = shoulder.get_meta("rest")
        var swinging: bool = side == "LeftArm" and throw >= 0.0
        shoulder.visible = lean > 0.0 or weapon != P.WEAPON_NONE or swinging
        var hand := rest + Vector3.DOWN * ARM_SIZE.y
        if weapon != P.WEAPON_NONE:
            if side == "RightArm":
                hand = held.transform * HAND
            else:
                hand = (held.transform * support(weapon)).lerp(RELOAD_POUCH, reload_fetch(reload))
        if swinging:
            hand = throw_hand(throw, rest + THROW_WIND, rest + THROW_REACH, hand)
            nade.position = hand
        if weapon != P.WEAPON_NONE or swinging:
            reach(shoulder, rest, hand)
        else:
            shoulder.transform = Transform3D(Basis(Vector3.RIGHT, -SPRINT_ARMS * lean), rest)
            shoulder.get_node("Mesh").scale.y = 1.0
            shoulder.get_node("Mesh").position.y = -ARM_SIZE.y / 2
    model.get_node("Label").position.y = P.PLAYER_HEIGHT + 0.3 - (P.CROUCH_DROP if crouched else 0.0)


## How far through a reload a player is, from 0 to 1, with `left` of
## `weapon`'s reload inputs to go, or -1 if they aren't reloading.
static func reload_progress(weapon: int, left: int) -> float:
    if weapon == P.WEAPON_NONE or left <= 0:
        return -1.0
    return 1.0 - left / float(P.WEAPONS[weapon].reload)


## How far a gun is into its reload pose, from 0 to 1, `progress` of the
## way through a reload (-1 for none).
static func reload_dip(progress: float) -> float:
    if progress < 0.0:
        return 0.0
    return smoothstep(0.0, 0.2, progress) * (1.0 - smoothstep(0.8, 1.0, progress))


## How far the other hand is from the gun toward the pouch, from 0 to 1,
## `progress` of the way through a reload (-1 for none).
static func reload_fetch(progress: float) -> float:
    if progress < RELOAD_FETCH.x or progress > RELOAD_FETCH.y:
        return 0.0
    return sin(PI * inverse_lerp(RELOAD_FETCH.x, RELOAD_FETCH.y, progress))


## How far through a throw `node` is, from 0 to 1, or -1 if it isn't
## throwing, after `delta` more seconds. `grenades` is how many the player
## has now: fewer than at the last call is a throw. Pass -1 while they're
## dead or out of sight, so the count a respawn brings doesn't look like one.
static func throwing(node: Node, grenades: int, delta: float) -> float:
    var last: int = node.get_meta("grenades", -1)
    node.set_meta("grenades", grenades)
    var t: float = node.get_meta("throw", -1.0)
    if grenades >= 0 and last >= 0 and grenades < last:
        t = 0.0
    elif t >= 0.0:
        t += delta / THROW_SECONDS
        if t >= 1.0 or grenades < 0:
            t = -1.0
    node.set_meta("throw", t)
    return t


## Where the throwing hand is `t` of the way through a throw: from `wind`
## out to `release` by THROW_RELEASE, fast at first, then back to `hold`.
static func throw_hand(t: float, wind: Vector3, release: Vector3, hold: Vector3) -> Vector3:
    if t < THROW_RELEASE:
        return wind.lerp(release, ease(t / THROW_RELEASE, 0.4))
    return release.lerp(hold, smoothstep(THROW_RELEASE, 1.0, t))


## A vehicle of `kind`: its boxes from P.VEHICLES, matching what shots
## hit, painted, with wheels, tracks, lights and glass for show. Its "paint"
## meta is the paint's material, and "Label" is a tag for who's inside. A
## tank's "Turret" turns about Y with its aim, and "Turret/Barrel" tips
## with it. A plane's "Prop" spins about Z.
static func vehicle(kind: int) -> Node3D:
    var stats: Dictionary = P.VEHICLES[kind]
    var root := Node3D.new()
    var paint := StandardMaterial3D.new()
    match kind:
        P.VEHICLE_TANK:
            _tank(root, stats, paint)
        P.VEHICLE_PLANE:
            _plane(root, stats, paint)
        _:
            _car(root, stats, paint)
    var top := 0.0
    for b in stats.boxes:
        top = maxf(top, b[0].y + b[1].y)
    var label := Label3D.new()
    label.name = "Label"
    label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
    label.position.y = top + 0.5
    root.add_child(label)
    root.set_meta("paint", paint)
    return root


## A car: the body painted, the cabin glazed under a painted roof, lamps,
## and tyres just outside the body.
static func _car(root: Node3D, stats: Dictionary, paint: Material) -> void:
    var glass := StandardMaterial3D.new()
    glass.albedo_color = Color(0.12, 0.15, 0.2)
    glass.roughness = 0.15
    var body: Array = stats.boxes[0]
    var cabin: Array = stats.boxes[1]
    root.add_child(box(body[0], body[1] * 2, paint))
    root.add_child(box(cabin[0], cabin[1] * 2, glass))
    # A roof over the glass, in the paint.
    var roof := Vector3(cabin[1].x * 2 + 0.04, 0.08, cabin[1].z * 2 + 0.04)
    root.add_child(box(cabin[0] + Vector3.UP * cabin[1].y, roof, paint))
    _lamps(root, body[1].x - 0.3, 0.1, body[0].z - body[1].z, body[0].z + body[1].z, Vector2(0.3, 0.14))
    for w in stats.wheels:
        # Just outside the body's side, so the two don't cut through each other.
        var at := Vector3(signf(w.x) * (body[1].x + TYRE_GAP + TYRE_WIDTH / 2), w.y, w.z)
        root.add_child(_wheel(at, stats.wheel_radius, TYRE_WIDTH, _rubber()))


## A pair of headlamps on the face at z `front` and of tail lamps on the
## face at z `back`, each `size` across and high, at ±`x` and height `y`.
static func _lamps(root: Node3D, x: float, y: float, front: float, back: float, size: Vector2) -> void:
    var lamp := StandardMaterial3D.new()
    lamp.albedo_color = Color(1.0, 0.95, 0.75)
    lamp.emission_enabled = true
    lamp.emission = Color(1.0, 0.9, 0.6)
    var tail := StandardMaterial3D.new()
    tail.albedo_color = Color(0.8, 0.05, 0.05)
    for side in [-1.0, 1.0]:
        root.add_child(box(Vector3(side * x, y, front), Vector3(size.x, size.y, 0.04), lamp))
        root.add_child(box(Vector3(side * x, y, back), Vector3(size.x, size.y, 0.04), tail))


## A tank: a painted hull over two tracks with road wheels on their
## outsides, lamps at each end, and a round turret (inside the square box shots hit) with a
## barrel reaching out to the gun's muzzle.
static func _tank(root: Node3D, stats: Dictionary, paint: Material) -> void:
    var hull: Array = stats.boxes[0]
    var half: Vector3 = hull[1]
    const TRACK_WIDTH := 0.5
    var rubber := _rubber()
    var steel := StandardMaterial3D.new()
    # Darker than the floor, so the barrel stands out against it.
    steel.albedo_color = Color(0.15, 0.15, 0.16)
    # The hull fills the box between the tracks and over them.
    root.add_child(box(hull[0] + Vector3(0, 0.15, 0), Vector3(half.x * 2 - 2 * TRACK_WIDTH, half.y * 2 - 0.3, half.z * 2), paint))
    root.add_child(box(hull[0] + Vector3(0, half.y - 0.1, 0), Vector3(half.x * 2, 0.2, half.z * 2), paint))
    var ground: float = -stats.ride_height
    for side in [-1.0, 1.0]:
        var track_top := half.y - 0.2
        var centre := Vector3(side * (half.x - TRACK_WIDTH / 2), (track_top + ground) / 2, 0)
        root.add_child(box(centre, Vector3(TRACK_WIDTH, track_top - ground, half.z * 2), rubber))
    for w in stats.wheels:
        root.add_child(_wheel(Vector3(signf(w.x) * (half.x + 0.03), w.y, w.z), stats.wheel_radius - 0.05, 0.06, steel))
    # On the hull between the tracks, so which way it's going shows from
    # either end whichever way the turret points.
    _lamps(root, half.x - TRACK_WIDTH - 0.3, hull[0].y + 0.15, hull[0].z - half.z, hull[0].z + half.z, Vector2(0.4, 0.2))
    var gun: Dictionary = stats.gun
    var turret := Node3D.new()
    turret.name = "Turret"
    turret.position = gun.turret.pivot
    var top: Array = stats.boxes[1]
    var dome := CylinderMesh.new()
    dome.top_radius = top[1].x * 0.8
    dome.bottom_radius = top[1].x
    dome.height = top[1].y * 2
    var dome_node := MeshInstance3D.new()
    dome_node.mesh = dome
    dome_node.material_override = paint
    turret.add_child(dome_node)
    var barrel := Node3D.new()
    barrel.name = "Barrel"
    turret.add_child(barrel)
    var muzzle: Vector3 = gun.muzzles[0]
    var breech: float = -top[1].z * 0.8
    barrel.add_child(box(Vector3(0, muzzle.y, breech), Vector3(0.5, 0.35, 0.3), steel))
    barrel.add_child(box(Vector3(0, muzzle.y, (breech + muzzle.z) / 2), Vector3(0.18, 0.18, breech - muzzle.z), steel))
    root.add_child(turret)


## A plane: a painted fuselage, wings, tailplane and fin, a glazed cockpit,
## a two-bladed propeller on the nose, a gun on each wing, and three wheels
## on struts.
static func _plane(root: Node3D, stats: Dictionary, paint: Material) -> void:
    for b in stats.boxes:
        root.add_child(box(b[0], b[1] * 2, paint))
    var body: Array = stats.boxes[0]
    var half: Vector3 = body[1]
    var glass := StandardMaterial3D.new()
    glass.albedo_color = Color(0.12, 0.15, 0.2)
    glass.roughness = 0.15
    root.add_child(box(Vector3(0, half.y - 0.1, -0.6), Vector3(half.x * 1.5, 0.4, 1.4), glass))
    var steel := StandardMaterial3D.new()
    steel.albedo_color = Color(0.25, 0.25, 0.27)
    var nose: float = body[0].z - half.z
    var prop := Node3D.new()
    prop.name = "Prop"
    prop.position = Vector3(0, 0, nose - 0.05)
    prop.add_child(box(Vector3.ZERO, Vector3(0.3, 0.3, 0.2), steel))
    prop.add_child(box(Vector3.ZERO, Vector3(0.16, stats.ride_height * 2 - 0.3, 0.04), steel))
    root.add_child(prop)
    for m in stats.gun.muzzles:
        root.add_child(box(m + Vector3(0, 0, 0.3), Vector3(0.08, 0.08, 0.6), steel))
    var wing: Array = stats.boxes[1]
    for w in stats.wheels:
        # Up to the fuselage for the nose wheel, the wing for the others.
        var top: float = (body[0].y - half.y) if w.x == 0.0 else (wing[0].y - wing[1].y)
        root.add_child(box(Vector3(w.x, (top + w.y) / 2, w.z), Vector3(0.08, top - w.y, 0.08), steel))
        root.add_child(_wheel(w, stats.wheel_radius, 0.2, _rubber()))


## A wheel `width` wide at `at`, turning about X.
static func _wheel(at: Vector3, radius: float, width: float, material: Material) -> MeshInstance3D:
    var tyre := CylinderMesh.new()
    tyre.top_radius = radius
    tyre.bottom_radius = radius
    tyre.height = width
    tyre.radial_segments = 10
    tyre.rings = 1
    var wheel := MeshInstance3D.new()
    wheel.mesh = tyre
    wheel.material_override = material
    wheel.position = at
    wheel.rotation.z = PI / 2
    return wheel


static func _rubber() -> StandardMaterial3D:
    var rubber := StandardMaterial3D.new()
    rubber.albedo_color = Color(0.07, 0.07, 0.07)
    return rubber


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


## An explosive barrel: a red cylinder as wide and tall as the one shots
## hit, standing on the node's origin. tools/barrel.gd shows the same in the
## editor; change both.
static func barrel() -> Node3D:
    var mesh := CylinderMesh.new()
    mesh.top_radius = P.BARREL_RADIUS
    mesh.bottom_radius = P.BARREL_RADIUS
    mesh.height = P.BARREL_HEIGHT
    var mat := StandardMaterial3D.new()
    mat.albedo_color = BARREL_RED
    mesh.material = mat
    var body := MeshInstance3D.new()
    body.mesh = mesh
    body.position.y = P.BARREL_HEIGHT / 2
    var node := Node3D.new()
    node.add_child(body)
    return node


## A capture-the-flag flag in `colour`: a pole standing on the node's
## origin with a cloth at the top, lit a little from inside so it reads at a
## distance. tools/flag_base.gd shows the same in the editor; change both.
static func flag(colour: Color) -> Node3D:
    var node := Node3D.new()
    var pole_mat := StandardMaterial3D.new()
    pole_mat.albedo_color = Color(0.85, 0.85, 0.8)
    var pole := CylinderMesh.new()
    pole.top_radius = 0.04
    pole.bottom_radius = 0.04
    pole.height = FLAG_HEIGHT
    var pole_node := MeshInstance3D.new()
    pole_node.mesh = pole
    pole_node.material_override = pole_mat
    pole_node.position.y = FLAG_HEIGHT / 2
    node.add_child(pole_node)
    var cloth_mat := StandardMaterial3D.new()
    cloth_mat.albedo_color = colour
    cloth_mat.emission_enabled = true
    cloth_mat.emission = colour
    cloth_mat.emission_energy_multiplier = 0.5
    cloth_mat.cull_mode = BaseMaterial3D.CULL_DISABLED
    var cloth := box(Vector3(0.45, FLAG_HEIGHT - 0.35, 0.0), Vector3(0.8, 0.55, 0.03), cloth_mat)
    cloth.name = "Cloth"
    node.add_child(cloth)
    return node


## A disc lying on the ground under the node's origin, `radius` across, in
## `colour` and see-through: a flag base's pad, or a conquest point's
## circle. Its material is the node's "paint" meta, to recolour it.
static func pad(radius: float, colour: Color) -> Node3D:
    var mesh := CylinderMesh.new()
    mesh.top_radius = radius
    mesh.bottom_radius = radius
    mesh.height = 0.05
    mesh.radial_segments = 48
    var mat := StandardMaterial3D.new()
    mat.albedo_color = Color(colour, 0.35)
    mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
    mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
    var disc := MeshInstance3D.new()
    disc.mesh = mesh
    disc.material_override = mat
    disc.position.y = 0.03
    disc.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
    var node := Node3D.new()
    node.add_child(disc)
    node.set_meta("paint", mat)
    return node


## The material for merged map boxes: the default brown checker if
## `checkered` (boxes with no colour of their own), or else each box's own
## colour, taken from the mesh's vertex colours.
static func box_material(checkered: bool) -> StandardMaterial3D:
    if checkered:
        return checker(BOX_COLOUR, Color(0.65, 0.55, 0.42))
    var mat := StandardMaterial3D.new()
    mat.vertex_color_use_as_albedo = true
    # Map colours are sRGB, like albedo_color.
    mat.vertex_color_is_srgb = true
    return mat


## World-space triplanar checker with 1 m squares, so scale reads the same
## on the floor and on every box. MSAA only smooths polygon edges, so the
## squares' edges need a texture big enough to filter (128 texels a square)
## and mipmaps, or distant floors shimmer.
static func checker(dark: Color, light: Color) -> StandardMaterial3D:
    const SQUARE := 128
    var img := Image.create(SQUARE * 2, SQUARE * 2, false, Image.FORMAT_RGB8)
    img.fill(dark)
    img.fill_rect(Rect2i(0, 0, SQUARE, SQUARE), light)
    img.fill_rect(Rect2i(SQUARE, SQUARE, SQUARE, SQUARE), light)
    img.generate_mipmaps()
    var mat := StandardMaterial3D.new()
    mat.albedo_texture = ImageTexture.create_from_image(img)
    mat.texture_filter = BaseMaterial3D.TEXTURE_FILTER_LINEAR_WITH_MIPMAPS_ANISOTROPIC
    mat.uv1_triplanar = true
    mat.uv1_world_triplanar = true
    mat.uv1_scale = Vector3.ONE * 0.5
    return mat
