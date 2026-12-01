extends RefCounted
## The game's actions and what they're bound to.
##
## WASD and mouse, space jumps, click fires, holding right click zooms, E
## picks up a weapon or gets into or out of a vehicle (whichever is nearer),
## Q or the mouse wheel swaps weapons, holding Shift sprints, holding Ctrl
## crouches, Tab shows scores. Driving, W and S drive and reverse (a
## plane's S brakes, and with neither held in the air it cruises), A and D
## steer (a tank turns on the spot, a plane rolls), and the mouse looks
## around. A tank's turret and a plane's nose turn to where you look, and
## click fires their gun. On a gamepad: sticks, right trigger fires, left
## trigger zooms, A jumps, X interacts, Y swaps, clicking the left stick
## sprints until you stop going forward, clicking the right stick crouches
## or stands back up, Back shows scores; driving, the left stick steers, the
## right trigger drives, the left trigger reverses and the right bumper
## fires.

const P := preload("res://net/protocol.gd")
## Held actions and the Input buttons they set.
const BUTTONS := {
	"jump": P.BTN_JUMP, "fire": P.BTN_FIRE, "interact": P.BTN_INTERACT, "swap": P.BTN_SWAP,
	"sprint": P.BTN_SPRINT, "crouch": P.BTN_CROUCH,
}


## Binds keyboard, mouse and gamepad, leaving alone any action the project
## settings define.
static func setup() -> void:
	var bindings := {
		"move_forward": [_key(KEY_W), _stick(JOY_AXIS_LEFT_Y, -1.0)],
		"move_back": [_key(KEY_S), _stick(JOY_AXIS_LEFT_Y, 1.0)],
		"move_left": [_key(KEY_A), _stick(JOY_AXIS_LEFT_X, -1.0)],
		"move_right": [_key(KEY_D), _stick(JOY_AXIS_LEFT_X, 1.0)],
		"look_left": [_stick(JOY_AXIS_RIGHT_X, -1.0)],
		"look_right": [_stick(JOY_AXIS_RIGHT_X, 1.0)],
		"look_up": [_stick(JOY_AXIS_RIGHT_Y, -1.0)],
		"look_down": [_stick(JOY_AXIS_RIGHT_Y, 1.0)],
		"jump": [_key(KEY_SPACE), _pad(JOY_BUTTON_A)],
		"fire": [_mouse(MOUSE_BUTTON_LEFT), _stick(JOY_AXIS_TRIGGER_RIGHT, 1.0)],
		# In a vehicle the right trigger drives, so its gun is on the bumper.
		"vehicle_fire": [_mouse(MOUSE_BUTTON_LEFT), _pad(JOY_BUTTON_RIGHT_SHOULDER)],
		"zoom": [_mouse(MOUSE_BUTTON_RIGHT), _stick(JOY_AXIS_TRIGGER_LEFT, 1.0)],
		"interact": [_key(KEY_E), _pad(JOY_BUTTON_X)],
		"accelerate": [_key(KEY_W), _stick(JOY_AXIS_TRIGGER_RIGHT, 1.0)],
		"reverse": [_key(KEY_S), _stick(JOY_AXIS_TRIGGER_LEFT, 1.0)],
		"steer_left": [_key(KEY_A), _stick(JOY_AXIS_LEFT_X, -1.0)],
		"steer_right": [_key(KEY_D), _stick(JOY_AXIS_LEFT_X, 1.0)],
		"swap": [_key(KEY_Q), _mouse(MOUSE_BUTTON_WHEEL_UP), _mouse(MOUSE_BUTTON_WHEEL_DOWN), _pad(JOY_BUTTON_Y)],
		"sprint": [_key(KEY_SHIFT), _pad(JOY_BUTTON_LEFT_STICK)],
		"crouch": [_key(KEY_CTRL), _pad(JOY_BUTTON_RIGHT_STICK)],
		"scoreboard": [_key(KEY_TAB), _pad(JOY_BUTTON_BACK)],
	}
	for action in bindings:
		if InputMap.has_action(action):
			continue
		# Fire and zoom need a trigger past half way; sticks have a small
		# dead zone.
		InputMap.add_action(action, 0.5 if action in ["fire", "zoom"] else 0.2)
		for ev in bindings[action]:
			InputMap.action_add_event(action, ev)


static func _key(code: Key) -> InputEvent:
	var ev := InputEventKey.new()
	ev.physical_keycode = code
	return ev


static func _mouse(button: MouseButton) -> InputEvent:
	var ev := InputEventMouseButton.new()
	ev.button_index = button
	return ev


static func _pad(button: JoyButton) -> InputEvent:
	var ev := InputEventJoypadButton.new()
	ev.button_index = button
	return ev


static func _stick(axis: JoyAxis, direction: float) -> InputEvent:
	var ev := InputEventJoypadMotion.new()
	ev.axis = axis
	ev.axis_value = direction
	return ev
