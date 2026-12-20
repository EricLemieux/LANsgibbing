extends Camera3D
## The view, and your own gun in front of it. main.gd places it each frame,
## at your eye (first_person), behind you on foot (third_person), behind the
## vehicle you're in (chase), or looking where you aim over one with a gun
## that you drive (aim_chase), then
## update() adds the zoom, recoil and shake on top and moves the gun.
## Recoil and shake only move what's drawn: where you aim is main.gd's _yaw
## and _pitch.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## Holding zoom on foot narrows the field of view to the weapon's zoom_fov
## (Models.WEAPON_LOOKS) over ZOOM_SECONDS. Looking slows to match (see
## look_scale), so the view crosses the screen at the same speed, and your
## gun comes up until you look along its sights (see ADS_EYE_RELIEF).
## A weapon with a scope_fov zooms on to it in the same time. Past zoom_fov
## you're looking through its scope (see scope()), and the gun goes once
## the scope is half way in.
const ZOOM_SECONDS := 0.12
## At full recoil your gun jumps RECOIL_KICK metres back with its barrel
## tipped up RECOIL_RISE radians, and the view tips up RECOIL_PUNCH degrees.
## The fraction of the kick left after one second is exp(-RECOIL_RETURN).
## Zoomed in, the view tips and shakes look_scale() times as far, so the
## crosshair jumps no further on screen than unzoomed and strays less from
## where you're aiming.
const RECOIL_KICK := 0.12
const RECOIL_RISE := 0.35
const RECOIL_PUNCH := 1.5
const RECOIL_RETURN := 12.0
## Taking SHAKE_DAMAGE or more in one go shakes the view by up to
## SHAKE_DEGREES (pitch, yaw, roll) for SHAKE_SECONDS. Smaller hits shake
## less, for less time. The shake wobbles about SHAKE_SPEED times a second.
const SHAKE_DAMAGE := 40.0
const SHAKE_DEGREES := Vector3(3.0, 3.0, 5.0)
const SHAKE_SECONDS := 0.5
const SHAKE_SPEED := 18.0
## An explosion of size 1 (Effects.explode) shakes the view within
## BLAST_SHAKE_RANGE metres, by up to BLAST_SHAKE right on top of it, less
## further off. Smaller blasts reach and shake less.
const BLAST_SHAKE_RANGE := 25.0
const BLAST_SHAKE := 1.0
## Your own gun: where its grip sits relative to the camera, and its size.
const VIEWMODEL_GRIP := Vector3(0.14, -0.16, -0.28)
const VIEWMODEL_SCALE := 1.0
## Your arms reach from shoulders here, below and behind the camera, to the
## gun's grip and Support node (see Models.arm).
const SHOULDER := Vector3(0.2, -0.3, 0.2)
## Zoomed in, the gun comes up until its Sights node (the rear sight) is in
## the middle of the view, ADS_EYE_RELIEF metres in front of the camera, so
## you look through it and over the front sight to where you aim.
## That is as it'd look unzoomed: the gun stays the same size on screen
## however far the view narrows. Recoil kicks it back ADS_KICK as far as at
## the hip, so it doesn't come through the camera.
const ADS_EYE_RELIEF := 0.15
## How close to the camera anything is drawn. Aiming down the sights puts
## the back of the gun only a few centimetres from the eye, so it's nearer
## than Godot's default of 0.05 m.
const NEAR := 0.02
const ADS_KICK := 0.3
## Reloading, the gun drops by RELOAD_LOWER and turns by Models.RELOAD_TILT
## at Models.reload_dip, and the left hand goes down out of sight to
## RELOAD_POUCH and back at Models.reload_fetch. Both ease to where the
## reload has them at RELOAD_EASE per second, so a stopped reload doesn't
## snap back.
const RELOAD_LOWER := Vector3(-0.03, -0.07, 0.02)
const RELOAD_POUCH := Vector3(-0.1, -0.45, -0.1)
const RELOAD_EASE := 6.0
## Throwing a grenade, the gun ducks down out of the way by THROW_LOWER at
## the middle of the throw, and the left hand swings from THROW_WIND, at
## the left edge of the view, out to THROW_REACH ahead (see
## Models.throw_hand).
const THROW_LOWER := Vector3(0.03, -0.1, 0.03)
const THROW_WIND := Vector3(-0.22, -0.05, -0.12)
const THROW_REACH := Vector3(-0.08, 0.02, -0.55)
## Walking, the gun sways in a figure of eight, SWAY metres across and up
## at walking speed (further sprinting), and rolls up to SWAY_ROLL radians:
## across and back once every Models.STRIDE metres, in step with the legs,
## and dipping with each step. Aiming down the sights cuts it to ADS_SWAY
## of that. The sway eases in and out at SWAY_EASE per second.
const SWAY := Vector2(0.012, 0.006)
const SWAY_ROLL := 0.03
const ADS_SWAY := 0.15
const SWAY_EASE := 8.0
## Sprinting, the gun drops RUN_LOWER and turns RUN_TILT radians (pitch,
## yaw, roll) across your chest, and shakes up to RUN_SHAKE metres and
## RUN_SHAKE_ROLL radians, about RUN_SHAKE_SPEED wobbles a second. The edges
## of the view blur by up to RUN_BLUR (the blur's radius in pixels at 1080
## lines tall), leaving the middle RUN_CLEAR of the screen sharp. Both ease
## in and out at RUN_EASE per second.
const RUN_LOWER := Vector3(-0.04, -0.06, 0.04)
const RUN_TILT := Vector3(-0.5, 0.6, 0.3)
const RUN_SHAKE := 0.008
const RUN_SHAKE_ROLL := 0.04
const RUN_SHAKE_SPEED := 14.0
const RUN_BLUR := 6.0
const RUN_CLEAR := 0.35
const RUN_EASE := 8.0
const BLUR_SHADER := """
shader_type canvas_item;
uniform sampler2D screen: hint_screen_texture, filter_linear_mipmap;
uniform float strength = 0.0;
uniform float radius = 6.0;
uniform float clear = 0.35;

void fragment() {
	vec2 from_middle = (SCREEN_UV - 0.5) * vec2(SCREEN_PIXEL_SIZE.y / SCREEN_PIXEL_SIZE.x, 1.0);
	float edge = smoothstep(clear * 0.5, 0.75, length(from_middle)) * strength;
	// Blur toward the middle, as if rushing forward, plus a little mip blur.
	vec2 offset = (SCREEN_UV - 0.5) * radius * edge * SCREEN_PIXEL_SIZE.y;
	vec3 sum = vec3(0.0);
	for (int i = 0; i < 8; i++) {
		sum += textureLod(screen, SCREEN_UV - offset * float(i), edge * 2.0).rgb;
	}
	COLOR = vec4(sum / 8.0, 1.0);
}
"""
## In a vehicle the camera follows it from CHASE_DISTANCE away, looking at a
## point CHASE_LOOK_HEIGHT above its centre, from CHASE_ELEVATION radians
## above level when the mouse hasn't tilted it.
const CHASE_DISTANCE := 7.0
const CHASE_LOOK_HEIGHT := 1.0
const CHASE_ELEVATION := 0.35
## Driving a vehicle with a gun, the camera looks along your aim through a
## point AIM_LOOK_HEIGHT over the vehicle's top, from AIM_BACK metres plus
## twice the vehicle's reach behind it, so the crosshair is where it aims.
## Over a turret it looks TURRET_TILT radians further down, so the barrel
## shows past the turret; the turret aims at what the crosshair is on anyway.
const AIM_LOOK_HEIGHT := 1.5
const AIM_BACK := 2.0
const TURRET_TILT := 0.2
## Third person, the camera sits THIRD_OFFSET from your eye (right, up and
## back along your aim), pulled in front of any wall in the way, and turns
## to look at what your aim is on, up to THIRD_LOOK_RANGE metres off, so the
## crosshair is where your shots go. How far off that is eases at
## THIRD_EASE per second (in proportion, so near and far ease alike), so the
## view doesn't jump as the aim crosses an edge.
const THIRD_OFFSET := Vector3(0.6, 0.3, 2.5)
const THIRD_LOOK_RANGE := 200.0
const THIRD_EASE := 15.0

## The field of view in degrees when not zoomed.
var base_fov := 75.0
## How far the gun has come up to the sights, from 0 to 1.
var _ads := 0.0
## How far into a sniper's scope we are, from 0 to 1.
var _scope := 0.0
## How many degrees the last weapon that zooms takes off the view, all the
## way in, so zooming out takes ZOOM_SECONDS too.
var _zoom_span := 1.0
## The kick from our last shot, times the weapon's `recoil`, easing to 0.
var _recoil := 0.0
## How shaken the view is from 0 to 1, falling to 0 over SHAKE_SECONDS.
var _trauma := 0.0
var _shake_noise := FastNoiseLite.new()
var _viewmodel: Node3D
## How far into the reload pose the gun is and how far the left hand has
## gone for rounds, each from 0 to 1, and how far through a throw we are
## (Models.throwing), -1 for none.
var _reload_dip := 0.0
var _fetch := 0.0
var _throw := -1.0
## The grenade in your left hand as you throw it.
var _grenade: Node3D
## Your arms, in your colour, which main.gd sets.
var sleeves := StandardMaterial3D.new()
var _arms: Array[Node3D] = []
## Where the camera was placed last frame, how far through a step the sway
## is (radians) and how big it is, from 0 to about 1.3 sprinting.
var _last_eye := Vector3.ZERO
var _step := 0.0
var _sway := 0.0
## How far into sprinting the gun and blur are, from 0 to 1.
var _run := 0.0
var _blur: ShaderMaterial
var _blur_rect: ColorRect
## How far off the point third person looks at is, or 0 when it last placed
## the camera some other way.
var _look_distance := 0.0


func _ready() -> void:
	fov = base_fov
	near = NEAR
	# One wobble per unit, so SHAKE_SPEED sets how fast the view shakes.
	_shake_noise.frequency = 1.0
	_viewmodel = Models.gun()
	_viewmodel.position = VIEWMODEL_GRIP
	_viewmodel.scale = Vector3.ONE * VIEWMODEL_SCALE
	add_child(_viewmodel)
	for i in 2:
		_arms.append(Models.arm(sleeves))
		add_child(_arms[i])
	_grenade = Models.grenade()
	_grenade.visible = false
	add_child(_grenade)
	# Under the HUD (layer 1), so the crosshair and text stay sharp.
	var layer := CanvasLayer.new()
	layer.layer = 0
	add_child(layer)
	_blur = ShaderMaterial.new()
	_blur.shader = Shader.new()
	_blur.shader.code = BLUR_SHADER
	_blur.set_shader_parameter("clear", RUN_CLEAR)
	_blur_rect = ColorRect.new()
	_blur_rect.material = _blur
	_blur_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_blur_rect.set_anchors_preset(Control.PRESET_FULL_RECT)
	_blur_rect.visible = false
	layer.add_child(_blur_rect)


## Looks out from `eye` along `yaw` and `pitch`.
func first_person(eye: Vector3, yaw: float, pitch: float) -> void:
	position = eye
	rotation = Vector3(pitch, yaw, 0.0)
	_look_distance = 0.0


## Looks from behind and over the right shoulder of someone whose eye is at
## `eye`, at what they aim at along `yaw` and `pitch`.
func third_person(eye: Vector3, yaw: float, pitch: float, delta: float) -> void:
	var view := Basis.from_euler(Vector3(pitch, yaw, 0.0))
	var ahead := view * Vector3.FORWARD
	var hit: float = Net.map.raycast(eye, ahead, THIRD_LOOK_RANGE) if Net.map != null else THIRD_LOOK_RANGE
	hit = maxf(hit, 0.5)
	if _look_distance <= 0.0:
		_look_distance = hit
	_look_distance = exp(lerpf(log(_look_distance), log(hit), minf(THIRD_EASE * delta, 1.0)))
	var offset := view * THIRD_OFFSET
	var reach := offset.length()
	var room: float = Net.map.raycast(eye, offset / reach, reach) if Net.map != null else reach
	position = eye + offset / reach * maxf(room - 0.3, 0.0)
	look_at(eye + ahead * _look_distance)


## Follows vehicle `v` (as interpolation samples it) from behind and above,
## turned by `yaw` and `pitch`, and pulls in front of any wall in the way.
func chase(v: Dictionary, yaw: float, pitch: float) -> void:
	var target: Vector3 = v.pos + Vector3.UP * CHASE_LOOK_HEIGHT
	var up := clampf(CHASE_ELEVATION - pitch, -0.2, 1.4)
	var back := Vector3(sin(yaw) * cos(up), sin(up), cos(yaw) * cos(up))
	var room: float = Net.map.raycast(target, back, CHASE_DISTANCE) if Net.map != null else CHASE_DISTANCE
	var at := target + back * maxf(room - 0.3, 1.0)
	at.y = maxf(at.y, 0.3)
	position = at
	look_at(target)
	_look_distance = 0.0


## Looks along `yaw` and `pitch` from behind and above vehicle `v` (as
## interpolation samples it), pulled in front of any wall in the way.
func aim_chase(v: Dictionary, yaw: float, pitch: float) -> void:
	if P.VEHICLES[v.kind].gun.turret != null:
		pitch -= TURRET_TILT
	var reach := 0.0
	var top := 0.0
	for b in P.VEHICLES[v.kind].boxes:
		reach = maxf(reach, b[0].length() + b[1].length())
		top = maxf(top, b[0].y + b[1].y)
	var target: Vector3 = v.pos + Vector3.UP * (top + AIM_LOOK_HEIGHT)
	var back := Basis.from_euler(Vector3(pitch, yaw, 0.0)) * Vector3.BACK
	var distance := AIM_BACK + 2.0 * reach
	var room: float = Net.map.raycast(target, back, distance) if Net.map != null else distance
	var at := target + back * maxf(room - 0.3, 1.0)
	at.y = maxf(at.y, 0.3)
	position = at
	rotation = Vector3(pitch, yaw, 0.0)
	_look_distance = 0.0


## Once placed for this frame: tips and shakes the view, zooms in or out,
## and shows `weapon` in hand (P.WEAPON_NONE for none), held low and
## shaking with the edges of the view blurred while `running`. `reload` is
## how far through a reload the player is (Models.reload_progress, -1 for
## none) and `grenades` how many they have, -1 while there's no one to
## throw them (see Models.throwing).
func update(delta: float, weapon: int, zoomed: bool, running := false, reload := -1.0, grenades := -1) -> void:
	_walk(delta)
	_run = move_toward(_run, 1.0 if running else 0.0, RUN_EASE * delta)
	_blur_rect.visible = _run > 0.0
	_blur.set_shader_parameter("strength", _run)
	_blur.set_shader_parameter("radius", RUN_BLUR * get_viewport().get_visible_rect().size.y / 1080.0)
	_jolt(delta)
	_reload_dip = move_toward(_reload_dip, Models.reload_dip(reload), RELOAD_EASE * delta)
	_fetch = move_toward(_fetch, Models.reload_fetch(reload), RELOAD_EASE * delta)
	_throw = Models.throwing(self, grenades, delta)
	var looks: Dictionary = Models.WEAPON_LOOKS.get(weapon, {})
	var sights_fov: float = minf(looks.get("zoom_fov", base_fov), base_fov)
	var end_fov: float = minf(looks.get("scope_fov", sights_fov), sights_fov)
	if end_fov < base_fov:
		_zoom_span = base_fov - end_fov
	fov = move_toward(fov, end_fov if zoomed else base_fov, _zoom_span / ZOOM_SECONDS * delta)
	_ads = clampf(inverse_lerp(base_fov, sights_fov, fov), 0.0, 1.0) if sights_fov < base_fov else 0.0
	_scope = clampf(inverse_lerp(sights_fov, end_fov, fov), 0.0, 1.0) if end_fov < sights_fov else 0.0
	Models.show_gun(_viewmodel, weapon if _scope < 0.5 else P.WEAPON_NONE)
	_aim_gun()


## How far the gun has come up to the sights, from 0 (at the hip) to 1.
func aiming() -> float:
	return _ads


## How far into a sniper's scope the view is, from 0 (not at all) to 1.
func scope() -> float:
	return _scope


## Scales mouse and stick looking by how far the camera is zoomed in.
func look_scale() -> float:
	return tan(deg_to_rad(fov) / 2) / tan(deg_to_rad(base_fov) / 2)


## Kicks the gun and view up by a shot from `weapon`.
func kick(weapon: int) -> void:
	_recoil = Models.WEAPON_LOOKS[weapon].recoil


## Shakes the view for a hit of `damage`.
func shake(damage: int) -> void:
	_trauma = minf(_trauma + damage / SHAKE_DAMAGE, 1.0)


## Shakes the view for an explosion of `size` at `at`.
func blast(at: Vector3, size: float) -> void:
	var reach := BLAST_SHAKE_RANGE * sqrt(size)
	var near := 1.0 - global_position.distance_to(at) / reach
	if near > 0.0:
		_trauma = minf(_trauma + BLAST_SHAKE * minf(size, 1.0) * near * near * 1.5, 1.0)


## The end of the gun's barrel, as if it held `weapon`, relative to the
## camera's position and unrotated aim.
func muzzle(weapon: int) -> Vector3:
	return _viewmodel.transform * Models.muzzle(weapon)


func reset() -> void:
	_recoil = 0.0
	_trauma = 0.0
	_run = 0.0
	_reload_dip = 0.0
	_fetch = 0.0


## Steps the sway by how far the camera moved across the ground since last
## frame. More than a metre (a respawn, a switch) doesn't count as walking.
func _walk(delta: float) -> void:
	var walked := Vector2(position.x - _last_eye.x, position.z - _last_eye.z).length()
	_last_eye = position
	if walked > 1.0 or delta <= 0.0:
		walked = 0.0
	_step = fmod(_step + walked / Models.STRIDE * TAU, TAU)
	var target := minf(walked / delta / P.MOVE_SPEED, P.SPRINT_SPEED / P.MOVE_SPEED)
	_sway = lerpf(_sway, target, minf(SWAY_EASE * delta, 1.0))


## Tips the view up by the recoil and shakes it by the trauma, on top of
## where it was placed this frame, and eases both off.
func _jolt(delta: float) -> void:
	_recoil *= exp(-RECOIL_RETURN * delta)
	_trauma = move_toward(_trauma, 0.0, delta / SHAKE_SECONDS)
	var steady := look_scale()
	var amount := SHAKE_DEGREES * _trauma * steady
	var t := Time.get_ticks_msec() / 1000.0 * SHAKE_SPEED
	# Each axis reads its own row of the noise, so they wobble separately.
	rotate_object_local(Vector3.UP, deg_to_rad(amount.y * _shake_noise.get_noise_2d(t, 10.0)))
	rotate_object_local(Vector3.RIGHT, deg_to_rad(amount.x * _shake_noise.get_noise_2d(t, 0.0) + _recoil * RECOIL_PUNCH * steady))
	rotate_object_local(Vector3.BACK, deg_to_rad(amount.z * _shake_noise.get_noise_2d(t, 20.0)))


## Places your gun between the hip and its sights, by how far it has come up, with the recoil,
## reload and throw on top.
func _aim_gun() -> void:
	var weapon: int = _viewmodel.get_meta("weapon")
	for a in _arms:
		a.visible = _viewmodel.visible
	_grenade.visible = _viewmodel.visible and _throw >= 0.0 and _throw < Models.THROW_LETGO
	if not _viewmodel.visible:
		return
	var zoom := _ads
	var sights := -Models.sights(weapon) * VIEWMODEL_SCALE + Vector3.FORWARD * ADS_EYE_RELIEF
	var grip := VIEWMODEL_GRIP.lerp(sights, zoom) + Vector3.BACK * _recoil * RECOIL_KICK * lerpf(1.0, ADS_KICK, zoom)
	var sway := _sway * lerpf(1.0, ADS_SWAY, zoom)
	grip += Vector3(sin(_step) * SWAY.x, -cos(2.0 * _step) * SWAY.y, 0.0) * sway
	var t := Time.get_ticks_msec() / 1000.0 * RUN_SHAKE_SPEED
	var jitter := Vector3(_shake_noise.get_noise_2d(t, 30.0), _shake_noise.get_noise_2d(t, 40.0), 0.0) * RUN_SHAKE
	grip += (RUN_LOWER + jitter) * _run
	grip += RELOAD_LOWER * _reload_dip + THROW_LOWER * (sin(PI * _throw) if _throw >= 0.0 else 0.0)
	var run_tilt := RUN_TILT * _run
	run_tilt.z += _shake_noise.get_noise_2d(t, 50.0) * RUN_SHAKE_ROLL * _run
	var tilt := Basis(Vector3.BACK, -sin(_step) * SWAY_ROLL * sway) * Basis.from_euler(run_tilt) * Basis(Vector3.RIGHT, _recoil * RECOIL_RISE) \
			* Basis.from_euler(Models.RELOAD_TILT * _reload_dip)
	var hip := Transform3D(tilt.scaled_local(Vector3.ONE * VIEWMODEL_SCALE), grip)
	# Squeezing camera space across but not in depth undoes the zoom on
	# screen without moving the gun out into walls.
	var shrink := look_scale()
	var squeeze := Transform3D(Basis.from_scale(Vector3(shrink, shrink, 1.0)), Vector3.ZERO)
	_viewmodel.transform = squeeze * hip
	Models.reach(_arms[0], SHOULDER, hip * Models.HAND)
	var hand := (hip * Models.support(weapon)).lerp(RELOAD_POUCH, _fetch)
	if _throw >= 0.0:
		hand = Models.throw_hand(_throw, THROW_WIND, THROW_REACH, hand)
	_grenade.position = squeeze * hand
	Models.reach(_arms[1], SHOULDER * Vector3(-1, 1, 1), hand)
	for a in _arms:
		a.transform = squeeze * a.transform
