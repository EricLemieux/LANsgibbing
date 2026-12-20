extends RefCounted
## The game's actions and what they're bound to.
##
## WASD and mouse, space jumps, click fires, holding right click zooms, E
## picks up a weapon or gets into or out of a vehicle (whichever is nearer),
## Q or the mouse wheel swaps weapons, R reloads, G throws a grenade,
## holding Shift sprints, holding Ctrl crouches, V switches between first
## and third person, Tab shows scores, Escape opens the menu. Driving, W and S drive
## and reverse (a plane's S brakes, and with neither held in the air it
## cruises), A and D steer (a tank turns on the spot, a plane rolls), and the
## mouse looks around. A tank's turret and a plane's nose turn to where you
## look, and click fires their gun. On a gamepad: sticks, right trigger
## fires, left trigger zooms, A jumps, X interacts, Y swaps, B reloads, LB
## throws a grenade, clicking the left stick sprints until you stop going
## forward, clicking the right stick
## crouches or stands back up, D-pad up switches between first and third
## person, Back shows scores, Start opens the menu;
## driving, the left stick steers, the right trigger drives, the left
## trigger reverses and the right bumper fires.
##
## Spectating, the same actions fly the free camera: move to go along the
## view, jump to rise, crouch to sink and sprint to go faster. Fire follows
## the next player and zoom the one before, going round every player and
## back to the free camera; interact flies free at once, and swap switches
## between seeing through the player's eyes and over their shoulder, as
## does the third-person key.
##
## Those are the defaults. The Escape menu rebinds everything in NAMES, and
## settings.gd keeps the bindings that differ from them, under [keys] and
## [buttons]. A binding is a string: "key:<physical keycode>",
## "mouse:<button>", "wheel" (either way), "pad:<button>" or
## "axis:<axis>:<1 or -1>". Each action has a list for the keyboard and
## mouse and one for the gamepad, where "" is an empty slot.

const P := preload("res://net/protocol.gd")
## Held actions and the Input buttons they set.
const BUTTONS := {
	"jump": P.BTN_JUMP, "fire": P.BTN_FIRE, "interact": P.BTN_INTERACT, "swap": P.BTN_SWAP,
	"sprint": P.BTN_SPRINT, "crouch": P.BTN_CROUCH, "reload": P.BTN_RELOAD, "throw": P.BTN_THROW,
}
## Indexes into a binding pair, and the settings section of each.
const KEYS := 0
const PAD := 1
const SECTIONS := ["keys", "buttons"]
## What the Escape menu calls each action it can rebind, in its order.
## Moving and looking on a gamepad are the sticks, so the gamepad list
## leaves out STICK_ACTIONS.
const NAMES := {
	"move_forward": "Move forward", "move_back": "Move back", "move_left": "Move left", "move_right": "Move right",
	"jump": "Jump", "crouch": "Crouch", "sprint": "Sprint", "fire": "Fire", "zoom": "Zoom",
	"swap": "Swap weapon", "reload": "Reload", "throw": "Throw grenade", "interact": "Pick up / get in or out",
	"third_person": "First / third person", "scoreboard": "Scores",
	"accelerate": "Drive", "reverse": "Reverse / brake", "steer_left": "Steer left", "steer_right": "Steer right",
	"vehicle_fire": "Vehicle gun",
}
const STICK_ACTIONS := ["move_forward", "move_back", "move_left", "move_right", "steer_left", "steer_right"]
## Fire and zoom need a trigger past half way; the rest use the dead zone
## setting.
const TRIGGER_ACTIONS := ["fire", "zoom"]
const TRIGGER_DEADZONE := 0.5
const MOUSE_NAMES := {
	MOUSE_BUTTON_LEFT: "Left click", MOUSE_BUTTON_RIGHT: "Right click", MOUSE_BUTTON_MIDDLE: "Middle click",
	MOUSE_BUTTON_WHEEL_LEFT: "Wheel left", MOUSE_BUTTON_WHEEL_RIGHT: "Wheel right",
	MOUSE_BUTTON_XBUTTON1: "Mouse 4", MOUSE_BUTTON_XBUTTON2: "Mouse 5",
}
## Xbox names, which most pads on PC follow.
const PAD_NAMES := {
	JOY_BUTTON_A: "A", JOY_BUTTON_B: "B", JOY_BUTTON_X: "X", JOY_BUTTON_Y: "Y",
	JOY_BUTTON_BACK: "Back", JOY_BUTTON_GUIDE: "Guide", JOY_BUTTON_START: "Start",
	JOY_BUTTON_LEFT_STICK: "Left stick click", JOY_BUTTON_RIGHT_STICK: "Right stick click",
	JOY_BUTTON_LEFT_SHOULDER: "LB", JOY_BUTTON_RIGHT_SHOULDER: "RB",
	JOY_BUTTON_DPAD_UP: "D-pad up", JOY_BUTTON_DPAD_DOWN: "D-pad down",
	JOY_BUTTON_DPAD_LEFT: "D-pad left", JOY_BUTTON_DPAD_RIGHT: "D-pad right",
}
const AXIS_NAMES := {
	JOY_AXIS_LEFT_X: ["Left stick left", "Left stick right"], JOY_AXIS_LEFT_Y: ["Left stick up", "Left stick down"],
	JOY_AXIS_RIGHT_X: ["Right stick left", "Right stick right"], JOY_AXIS_RIGHT_Y: ["Right stick up", "Right stick down"],
	JOY_AXIS_TRIGGER_LEFT: ["LT", "LT"], JOY_AXIS_TRIGGER_RIGHT: ["RT", "RT"],
}


## Every action's default bindings: [keyboard and mouse, gamepad].
static func defaults() -> Dictionary:
	return {
		"move_forward": [[_key(KEY_W)], [_axis(JOY_AXIS_LEFT_Y, -1)]],
		"move_back": [[_key(KEY_S)], [_axis(JOY_AXIS_LEFT_Y, 1)]],
		"move_left": [[_key(KEY_A)], [_axis(JOY_AXIS_LEFT_X, -1)]],
		"move_right": [[_key(KEY_D)], [_axis(JOY_AXIS_LEFT_X, 1)]],
		"look_left": [[], [_axis(JOY_AXIS_RIGHT_X, -1)]],
		"look_right": [[], [_axis(JOY_AXIS_RIGHT_X, 1)]],
		"look_up": [[], [_axis(JOY_AXIS_RIGHT_Y, -1)]],
		"look_down": [[], [_axis(JOY_AXIS_RIGHT_Y, 1)]],
		"jump": [[_key(KEY_SPACE)], [_pad(JOY_BUTTON_A)]],
		"fire": [[_mouse(MOUSE_BUTTON_LEFT)], [_axis(JOY_AXIS_TRIGGER_RIGHT, 1)]],
		# In a vehicle the right trigger drives, so its gun is on the bumper.
		"vehicle_fire": [[_mouse(MOUSE_BUTTON_LEFT)], [_pad(JOY_BUTTON_RIGHT_SHOULDER)]],
		"zoom": [[_mouse(MOUSE_BUTTON_RIGHT)], [_axis(JOY_AXIS_TRIGGER_LEFT, 1)]],
		"interact": [[_key(KEY_E)], [_pad(JOY_BUTTON_X)]],
		"accelerate": [[_key(KEY_W)], [_axis(JOY_AXIS_TRIGGER_RIGHT, 1)]],
		"reverse": [[_key(KEY_S)], [_axis(JOY_AXIS_TRIGGER_LEFT, 1)]],
		"steer_left": [[_key(KEY_A)], [_axis(JOY_AXIS_LEFT_X, -1)]],
		"steer_right": [[_key(KEY_D)], [_axis(JOY_AXIS_LEFT_X, 1)]],
		"swap": [[_key(KEY_Q), "wheel"], [_pad(JOY_BUTTON_Y)]],
		"reload": [[_key(KEY_R)], [_pad(JOY_BUTTON_B)]],
		"throw": [[_key(KEY_G)], [_pad(JOY_BUTTON_LEFT_SHOULDER)]],
		"sprint": [[_key(KEY_SHIFT)], [_pad(JOY_BUTTON_LEFT_STICK)]],
		"crouch": [[_key(KEY_CTRL)], [_pad(JOY_BUTTON_RIGHT_STICK)]],
		"third_person": [[_key(KEY_V)], [_pad(JOY_BUTTON_DPAD_UP)]],
		"scoreboard": [[_key(KEY_TAB)], [_pad(JOY_BUTTON_BACK)]],
		# Not in NAMES: Escape and Start always open the menu, and cancel
		# rebinding.
		"menu": [[_key(KEY_ESCAPE)], [_pad(JOY_BUTTON_START)]],
	}


## Binds every action as `settings` says, replacing whatever it was bound to.
static func apply(settings) -> void:
	var all := defaults()
	var deadzone: float = settings.get_value("gamepad/deadzone")
	for action: String in all:
		if not InputMap.has_action(action):
			InputMap.add_action(action)
		InputMap.action_set_deadzone(action, TRIGGER_DEADZONE if action in TRIGGER_ACTIONS else deadzone)
		InputMap.action_erase_events(action)
		for device in [KEYS, PAD]:
			for binding: String in bindings(settings, action, device):
				for ev in _events(binding):
					InputMap.action_add_event(action, ev)


## What `action` is bound to on `device` (KEYS or PAD).
static func bindings(settings, action: String, device: int) -> Array:
	var list: Variant = settings.get_value(_key_of(action, device), defaults()[action][device])
	if list is Array and list.all(func(b: Variant) -> bool: return b is String):
		return list
	return defaults()[action][device]


## Binds slot `slot` of `action` on `device` to `binding` ("" to clear it).
static func set_binding(settings, action: String, device: int, slot: int, binding: String) -> void:
	var list := bindings(settings, action, device).duplicate()
	while list.size() <= slot:
		list.append("")
	list[slot] = binding
	while not list.is_empty() and list.back() == "":
		list.pop_back()
	settings.set_value(_key_of(action, device), list, defaults()[action][device])


## Puts every binding on `device` back to its default.
static func reset(settings, device: int) -> void:
	settings.reset(SECTIONS[device] + "/")


## The binding a press of `ev` would make, or "" if it isn't a press that
## can be bound.
static func binding_of(ev: InputEvent) -> String:
	if ev is InputEventKey and ev.pressed and not ev.echo:
		return "key:%d" % (ev.physical_keycode if ev.physical_keycode != KEY_NONE else ev.keycode)
	if ev is InputEventMouseButton and ev.pressed:
		if ev.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			return "wheel"
		return "mouse:%d" % ev.button_index
	if ev is InputEventJoypadButton and ev.pressed:
		return "pad:%d" % ev.button_index
	if ev is InputEventJoypadMotion and absf(ev.axis_value) > TRIGGER_DEADZONE:
		return _axis(ev.axis, signf(ev.axis_value))
	return ""


## Which device a binding is on: KEYS or PAD.
static func device_of(binding: String) -> int:
	return PAD if binding.begins_with("pad:") or binding.begins_with("axis:") else KEYS


## A binding as the menu shows it.
static func binding_text(binding: String) -> String:
	var parts := binding.split(":")
	match parts[0]:
		"":
			return "-"
		"wheel":
			return "Mouse wheel"
		"key":
			# The key's name in the keyboard layout, where the display server
			# knows it (headless doesn't), else its US QWERTY name.
			var code := int(parts[1]) as Key
			if DisplayServer.get_name() != "headless":
				var mapped := DisplayServer.keyboard_get_keycode_from_physical(code)
				code = mapped if mapped != KEY_NONE else code
			return OS.get_keycode_string(code)
		"mouse":
			return MOUSE_NAMES.get(int(parts[1]), "Mouse %s" % parts[1])
		"pad":
			return PAD_NAMES.get(int(parts[1]), "Button %s" % parts[1])
		"axis":
			if parts.size() == 3 and AXIS_NAMES.has(int(parts[1])):
				return AXIS_NAMES[int(parts[1])][1 if int(parts[2]) > 0 else 0]
			return "Axis %s" % binding.trim_prefix("axis:")
	return binding


static func _key_of(action: String, device: int) -> String:
	return "%s/%s" % [SECTIONS[device], action]


## The InputEvents for a binding: one, or two for the wheel, or none for an
## empty slot or one that doesn't parse.
static func _events(binding: String) -> Array[InputEvent]:
	var parts := binding.split(":")
	var events: Array[InputEvent] = []
	match parts[0]:
		"wheel":
			for button in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
				var ev := InputEventMouseButton.new()
				ev.button_index = button
				events.append(ev)
		"key" when parts.size() == 2:
			var ev := InputEventKey.new()
			ev.physical_keycode = int(parts[1]) as Key
			events.append(ev)
		"mouse" when parts.size() == 2:
			var ev := InputEventMouseButton.new()
			ev.button_index = int(parts[1]) as MouseButton
			events.append(ev)
		"pad" when parts.size() == 2:
			var ev := InputEventJoypadButton.new()
			ev.button_index = int(parts[1]) as JoyButton
			events.append(ev)
		"axis" when parts.size() == 3:
			var ev := InputEventJoypadMotion.new()
			ev.axis = int(parts[1]) as JoyAxis
			ev.axis_value = signf(int(parts[2]))
			events.append(ev)
	return events


static func _key(code: Key) -> String:
	return "key:%d" % code


static func _mouse(button: MouseButton) -> String:
	return "mouse:%d" % button


static func _pad(button: JoyButton) -> String:
	return "pad:%d" % button


static func _axis(axis: JoyAxis, direction: float) -> String:
	return "axis:%d:%d" % [axis, direction]
