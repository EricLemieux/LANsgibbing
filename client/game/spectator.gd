extends RefCounted
## The view while spectating: a free camera that flies through walls, or
## following a player through their eyes or from over their shoulder,
## looking where they look. main.gd turns input into fly() and the follow
## calls, and place() puts the camera each frame.

const P := preload("res://net/protocol.gd")
const Movement := preload("res://net/movement.gd")

## Flying speeds in m/s, and sprinting.
const FLY_SPEED := 12.0
const FLY_FAST_SPEED := 36.0
## Following, the camera sits this far behind the player's eye along their
## aim, and this far above that, pulled in front of any wall in the way.
const FOLLOW_BACK := 3.0
const FOLLOW_UP := 0.5
## The free camera starts over the middle of the map, this far up for each
## metre of the map's longer half, looking down at START_PITCH.
const START_HEIGHT := 0.4
const START_PITCH := -0.6

## Where the free camera is.
var pos := Vector3.ZERO
## The player being followed, or -1 flying free.
var following := -1
## Following through the player's eyes, not from over their shoulder.
var first_person := true


## Puts the free camera over the middle of `map` and returns the pitch to
## start looking at, since the caller owns where we look.
func reset(map) -> float:
	following = -1
	var b: Vector4 = map.bounds
	var half := maxf(b.z - b.x, b.w - b.y) / 2
	pos = Vector3((b.x + b.z) / 2, half * START_HEIGHT + 2.0, (b.y + b.w) / 2 + half * 0.5)
	return START_PITCH


## Flies the free camera for `delta` seconds: `move` along the view (x
## right, y forward), `rise` up or down (-1 to 1), faster when `fast`.
func fly(delta: float, move: Vector2, rise: float, fast: bool, yaw: float, pitch: float) -> void:
	if following >= 0:
		return
	var view := Basis.from_euler(Vector3(pitch, yaw, 0.0))
	var dir := view * Vector3(move.x, 0.0, -move.y) + Vector3.UP * rise
	pos += dir.limit_length(1.0) * (FLY_FAST_SPEED if fast else FLY_SPEED) * delta
	pos.y = maxf(pos.y, 0.3)


## Follows the next player after the one followed (by ID), or the one
## before with `step` -1. The free camera comes between the last and the
## first, so stepping goes round every player and back to flying free.
## `ids` are the players in the game.
func follow_next(ids: Array, step := 1) -> void:
	var order := ids.duplicate()
	order.sort()
	order.push_front(-1)
	var i := order.find(following)
	following = order[posmod(i + step, order.size())] if i >= 0 else -1


## Stops following and flies free from where `camera` is, returning the
## [yaw, pitch] it was looking along.
func fly_free(camera: Camera3D) -> Array:
	following = -1
	pos = camera.position
	var ahead := -camera.global_basis.z
	return [atan2(-ahead.x, -ahead.z), asin(clampf(ahead.y, -1.0, 1.0))]


## Places `camera` for this frame: at the eyes or over the shoulder of the
## player being followed, as `interp` draws them (behind their vehicle in
## one), or at the free camera looking along `yaw` and `pitch`.
func place(camera, interp, yaw: float, pitch: float) -> void:
	var s: Dictionary = interp.sample(following) if following >= 0 else {}
	if s.is_empty():
		camera.first_person(pos, yaw, pitch)
		return
	if s.vehicle >= 0:
		var v: Dictionary = interp.sample_vehicle(s.vehicle)
		if not v.is_empty():
			camera.chase(v, s.yaw, s.pitch)
			return
	var eye: Vector3 = s.pos + Vector3.UP * Movement.eye_height(s.crouched)
	if first_person:
		camera.first_person(eye, s.yaw, s.pitch)
		return
	var back := Basis.from_euler(Vector3(s.pitch, s.yaw, 0.0)) * Vector3.BACK + Vector3.UP * (FOLLOW_UP / FOLLOW_BACK)
	back = back.normalized()
	var reach := FOLLOW_BACK * Vector2(1.0, FOLLOW_UP / FOLLOW_BACK).length()
	var room: float = Net.map.raycast(eye, back, reach) if Net.map != null else reach
	camera.first_person(eye + back * maxf(room - 0.3, 0.5), s.yaw, s.pitch)


## The player whose eyes the camera is in, whose model shouldn't be drawn
## round it, or -1.
func inside() -> int:
	return following if first_person else -1


## The gun to draw in front of the camera: the one the player whose eyes
## we're in holds, as `interp` draws them, like their own view would.
func weapon(interp) -> int:
	var s: Dictionary = interp.sample(inside()) if inside() >= 0 else {}
	if s.is_empty() or s.vehicle >= 0 or not s.alive:
		return P.WEAPON_NONE
	return s.weapon


## Whether the player we're watching through the eyes of is sprinting.
func sprinting(interp) -> bool:
	if inside() < 0:
		return false
	var s: Dictionary = interp.sample(inside())
	return not s.is_empty() and s.sprinting


## Whether the player we're watching through the eyes of is aiming down
## the sights.
func zoomed(interp) -> bool:
	if inside() < 0:
		return false
	var s: Dictionary = interp.sample(inside())
	return not s.is_empty() and s.zoomed


## What the HUD says we're watching. `names` are players' names by ID.
func describe(names: Dictionary) -> String:
	if following >= 0:
		return "%s %s" % ["watching" if first_person else "following", names.get(following, "?")]
	return "free camera"
