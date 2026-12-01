extends Camera3D
## The view, and your own gun in front of it. main.gd places it each frame,
## at your eye (first_person), behind the vehicle you're in (chase), or
## looking where you aim over one with a gun that you drive (aim_chase), then
## update() adds the zoom, recoil and shake on top and moves the gun.
## Recoil and shake only move what's drawn: where you aim is main.gd's _yaw
## and _pitch.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## Holding zoom on foot narrows the field of view to ZOOM_FOV degrees over
## ZOOM_SECONDS. Looking slows to match (see look_scale), so the view
## crosses the screen at the same speed, and your gun slides under the
## crosshair (see ADS_GRIP_Z).
const ZOOM_FOV := 30.0
const ZOOM_SECONDS := 0.12
## A sniper zooms further, to SCOPE_FOV, in the same time. Past ZOOM_FOV
## you're looking through its scope (see scope()), and the gun goes once
## the scope is half way in.
const SCOPE_FOV := 15.0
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
## Your own gun: where its grip sits relative to the camera, and its size.
const VIEWMODEL_GRIP := Vector3(0.2, -0.22, -0.45)
const VIEWMODEL_SCALE := 0.6
## Zoomed in, the gun slides below the middle of the view, this far in
## front of the camera, with the top of its box ADS_DROP metres below the
## crosshair: low enough to see past, close enough that its back runs off
## the bottom of the screen.
## Both are as they'd look unzoomed: the gun stays the same size on screen
## however far the view narrows. Recoil kicks it back ADS_KICK as far as at
## the hip, so it doesn't come through the camera.
const ADS_GRIP_Z := -0.17
const ADS_DROP := 0.05
const ADS_KICK := 0.3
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

## The field of view in degrees when not zoomed.
var base_fov := 75.0
## How far into a sniper's scope we are, from 0 to 1.
var _scope := 0.0
## The kick from our last shot, times the weapon's `recoil`, easing to 0.
var _recoil := 0.0
## How shaken the view is from 0 to 1, falling to 0 over SHAKE_SECONDS.
var _trauma := 0.0
var _shake_noise := FastNoiseLite.new()
var _viewmodel: Node3D


func _ready() -> void:
	fov = base_fov
	# One wobble per unit, so SHAKE_SPEED sets how fast the view shakes.
	_shake_noise.frequency = 1.0
	_viewmodel = Models.gun()
	_viewmodel.position = VIEWMODEL_GRIP
	_viewmodel.scale = Vector3.ONE * VIEWMODEL_SCALE
	add_child(_viewmodel)


## Looks out from `eye` along `yaw` and `pitch`.
func first_person(eye: Vector3, yaw: float, pitch: float) -> void:
	position = eye
	rotation = Vector3(pitch, yaw, 0.0)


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


## Once placed for this frame: tips and shakes the view, zooms in or out,
## and shows `weapon` in hand (P.WEAPON_NONE for none).
func update(delta: float, weapon: int, zoomed: bool) -> void:
	_jolt(delta)
	var zoom_fov := SCOPE_FOV if weapon == P.WEAPON_SNIPER else ZOOM_FOV
	fov = move_toward(fov, zoom_fov if zoomed else base_fov, (base_fov - zoom_fov) / ZOOM_SECONDS * delta)
	_scope = clampf(inverse_lerp(ZOOM_FOV, SCOPE_FOV, fov), 0.0, 1.0) if weapon == P.WEAPON_SNIPER else 0.0
	Models.show_gun(_viewmodel, weapon if _scope < 0.5 else P.WEAPON_NONE)
	_aim_gun()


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


## The end of the gun's barrel, as if it held `weapon`, relative to the
## camera's position and unrotated aim.
func muzzle(weapon: int) -> Vector3:
	var look: Dictionary = Models.WEAPON_LOOKS[weapon]
	return _viewmodel.transform * Vector3(0, 0, Models.GRIP_BACK - look.size.z)


func reset() -> void:
	_recoil = 0.0
	_trauma = 0.0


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


## Places your gun between the hip and the middle of the view, by how far
## the camera has zoomed, with the recoil on top.
func _aim_gun() -> void:
	var weapon: int = _viewmodel.get_meta("weapon")
	if weapon == P.WEAPON_NONE:
		return
	var zoom := clampf(inverse_lerp(base_fov, ZOOM_FOV, fov), 0.0, 1.0) if base_fov > ZOOM_FOV else 0.0
	var sights := Vector3(0.0, -Models.WEAPON_LOOKS[weapon].size.y / 2 * VIEWMODEL_SCALE - ADS_DROP, ADS_GRIP_Z)
	var grip := VIEWMODEL_GRIP.lerp(sights, zoom) + Vector3.BACK * _recoil * RECOIL_KICK * lerpf(1.0, ADS_KICK, zoom)
	var hip := Transform3D(Basis(Vector3.RIGHT, _recoil * RECOIL_RISE).scaled_local(Vector3.ONE * VIEWMODEL_SCALE), grip)
	# Squeezing camera space across but not in depth undoes the zoom on
	# screen without moving the gun out into walls.
	var shrink := look_scale()
	_viewmodel.transform = Transform3D(Basis.from_scale(Vector3(shrink, shrink, 1.0)), Vector3.ZERO) * hip
