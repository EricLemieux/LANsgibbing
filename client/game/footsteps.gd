extends RefCounted
## When players' feet hit the ground, for their sounds: a step every stride
## walked on the ground, and a landing on touching down after a fall.
## main.gd feeds it where each player is drawn each frame. It knows nothing
## about sound; update() says what happened.

## Metres between steps walking, sprinting and crouched. Walking at
## P.MOVE_SPEED that's a step every 0.4 s.
const STRIDE := 2.4
const SPRINT_STRIDE := 3.2
const CROUCH_STRIDE := 1.4
## In the air at least this long, touching down is a landing.
const LAND_AIR_SECONDS := 0.3
## Further than this in one frame is a respawn, not walking.
const TELEPORT_METRES := 3.0
## How far below the feet the ground can be and still count, for players
## we only see interpolated.
const GROUND_PROBE := 0.15

## player_id -> {pos, travelled, air}
var _feet := {}


## What `id`'s feet did since the last call: "footstep", "land" or "".
func update(id: int, pos: Vector3, grounded: bool, sprinting: bool, crouched: bool, delta: float) -> String:
	var feet: Dictionary = _feet.get(id, {})
	if feet.is_empty() or feet.pos.distance_to(pos) > TELEPORT_METRES:
		_feet[id] = {"pos": pos, "travelled": 0.0, "air": 0.0}
		return ""
	var moved := Vector2(pos.x - feet.pos.x, pos.z - feet.pos.z).length()
	feet.pos = pos
	if not grounded:
		feet.air += delta
		return ""
	var landed: bool = feet.air >= LAND_AIR_SECONDS
	feet.air = 0.0
	if landed:
		# Half a stride on, so the next step doesn't come straight after.
		feet.travelled = STRIDE / 2
		return "land"
	feet.travelled += moved
	var stride := SPRINT_STRIDE if sprinting else CROUCH_STRIDE if crouched else STRIDE
	if feet.travelled < stride:
		return ""
	feet.travelled = fmod(feet.travelled, stride)
	return "footstep"


## Whether there's ground just under feet at `pos` on `map`.
static func on_ground(map, pos: Vector3) -> bool:
	return map.raycast(pos + Vector3.UP * 0.1, Vector3.DOWN, 0.1 + GROUND_PROBE) < 0.1 + GROUND_PROBE


func forget(id: int) -> void:
	_feet.erase(id)


func clear() -> void:
	_feet.clear()
