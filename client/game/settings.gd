extends RefCounted
## The player's settings, kept in PATH between runs: what the connect screen
## remembers (name, colour, server) and everything the Escape menu sets.
## Keys are "section/name", the way PATH stores them.
##
## Only values that differ from their default are written, so a changed
## default reaches everyone who never touched that setting. DEFAULTS holds
## all but the bindings, whose defaults are in controls.gd. set_value emits
## `changed`, and main.gd applies the change: apply_display() for the window
## and renderer, the rest itself.

signal changed(key: String)

const PATH := "user://settings.cfg"
const DEFAULTS := {
	## 0xRRGGBB, or -1 to let the server choose (the colour it saved for our
	## name, or a default).
	"player/colour": -1,
	## Empty for the login name.
	"player/name": "",
	## The UUID the server knows us by, so we can change our name. main.gd
	## makes one on the first run.
	"player/id": "",
	## host:port, or empty for this machine on the default port.
	"player/address": "",
	"display/window_mode": Window.MODE_WINDOWED,
	## The window's size while windowed; zero leaves it as Godot opens it.
	"display/resolution": Vector2i.ZERO,
	"display/vsync": DisplayServer.VSYNC_ENABLED,
	## Frames a second at most; 0 for no limit.
	"display/max_fps": 0,
	## The 3D view renders at this fraction of the window's size, scaled up
	## by `upscaler`.
	"display/render_scale": 1.0,
	"display/upscaler": Viewport.SCALING_3D_MODE_BILINEAR,
	"display/msaa": Viewport.MSAA_4X,
	"display/screen_aa": Viewport.SCREEN_SPACE_AA_DISABLED,
	"display/taa": false,
	## 0 off, then SHADOW_SIZES[1..3] and SHADOW_FILTERS[1..3].
	"display/shadows": 2,
	## Vertical, in degrees, when not zoomed.
	"display/fov": 75.0,
	"display/show_stats": true,
	## Your own view from behind and over the shoulder on foot, not through
	## your eyes. The third_person action flips it.
	"display/third_person": false,
	## Times the usual blood and gibs; 0 is none.
	"display/gore": 1.0,
	## Every sound, from 0 (silent) to 1.
	"audio/volume": 1.0,
	## Times main.gd's MOUSE_SENSITIVITY.
	"mouse/sensitivity": 1.0,
	"mouse/invert_y": false,
	## Pressing crouch or zoom once holds it until pressed again.
	"mouse/toggle_crouch": false,
	"mouse/toggle_zoom": false,
	## Times main.gd's STICK_LOOK_SPEED.
	"gamepad/look_speed": 1.0,
	"gamepad/invert_y": false,
	## How far a stick or trigger moves before it counts. Fire and zoom
	## always need a trigger past half way.
	"gamepad/deadzone": 0.2,
}
## The sun's shadow map size and soft shadow filter for each shadow level.
## Medium is Godot's default.
const SHADOW_SIZES := [0, 2048, 4096, 8192]
const SHADOW_FILTERS := [
	RenderingServer.SHADOW_QUALITY_HARD, RenderingServer.SHADOW_QUALITY_HARD,
	RenderingServer.SHADOW_QUALITY_SOFT_LOW, RenderingServer.SHADOW_QUALITY_SOFT_HIGH,
]
## Godot options that place or size the window. Given any of them (as
## `just dev` does), the window settings are left alone.
const WINDOW_ARGS := ["--windowed", "-w", "--fullscreen", "-f", "--maximized", "-m", "--resolution", "--position", "--screen"]

## Only the values that differ from their defaults.
var _values := {}
var _dirty := false


## Reads PATH. A missing file (the first run) or a value of the wrong type
## leaves the defaults.
func read() -> void:
	var cfg := ConfigFile.new()
	if cfg.load(PATH) != OK:
		return
	for section in cfg.get_sections():
		for entry in cfg.get_section_keys(section):
			var key := "%s/%s" % [section, entry]
			var value: Variant = cfg.get_value(section, entry)
			if not DEFAULTS.has(key) or typeof(value) == typeof(DEFAULTS[key]):
				_values[key] = value


## Writes PATH if anything changed since it was read or last written.
func write() -> void:
	if not _dirty:
		return
	var cfg := ConfigFile.new()
	for key: String in _values:
		var parts := key.split("/", true, 1)
		cfg.set_value(parts[0], parts[1], _values[key])
	var err := cfg.save(PATH)
	if err != OK:
		push_warning("couldn't save %s: %s" % [PATH, error_string(err)])
	_dirty = false


## The value of `key`, or its default. Keys not in DEFAULTS (bindings) pass
## their own.
func get_value(key: String, fallback: Variant = null) -> Variant:
	if _values.has(key):
		return _values[key]
	return DEFAULTS[key] if fallback == null else fallback


## Sets `key`, forgetting it when it's the default (DEFAULTS', or
## `fallback` for keys not there), and emits `changed` if it changed.
func set_value(key: String, value: Variant, fallback: Variant = null) -> void:
	if get_value(key, fallback) == value:
		return
	if value == (DEFAULTS[key] if fallback == null else fallback):
		_values.erase(key)
	else:
		_values[key] = value
	_dirty = true
	changed.emit(key)


## Puts every key starting with `prefix` back to its default, then emits
## `changed` once, with the prefix.
func reset(prefix: String) -> void:
	for key: String in _values.keys():
		if key.begins_with(prefix):
			_values.erase(key)
			_dirty = true
	changed.emit(prefix)


## Applies the window and renderer settings, all of them or just `key`.
## `window` is the game's root window.
func apply_display(window: Window, key := "") -> void:
	var all := key.is_empty()
	if (all or key == "display/window_mode" or key == "display/resolution") and _window_is_ours():
		window.mode = get_value("display/window_mode")
		var size: Vector2i = get_value("display/resolution")
		if window.mode == Window.MODE_WINDOWED and size != Vector2i.ZERO:
			window.size = size
			window.move_to_center()
	if all or key == "display/vsync":
		DisplayServer.window_set_vsync_mode(get_value("display/vsync"))
	if all or key == "display/max_fps":
		Engine.max_fps = get_value("display/max_fps")
	if all or key == "display/render_scale":
		window.scaling_3d_scale = get_value("display/render_scale")
	if all or key == "display/upscaler":
		window.scaling_3d_mode = get_value("display/upscaler")
	if all or key == "display/msaa":
		window.msaa_3d = get_value("display/msaa")
	if all or key == "display/screen_aa":
		window.screen_space_aa = get_value("display/screen_aa")
	if all or key == "display/taa":
		window.use_taa = get_value("display/taa")
	if all or key == "display/shadows":
		var level: int = get_value("display/shadows")
		if level > 0:
			RenderingServer.directional_shadow_atlas_set_size(SHADOW_SIZES[level], true)
			RenderingServer.directional_soft_shadow_filter_set_quality(SHADOW_FILTERS[level])


## Whether the window is ours to place and size: not headless, and not
## placed or sized on the command line.
func _window_is_ours() -> bool:
	if DisplayServer.get_name() == "headless":
		return false
	for arg in OS.get_cmdline_args():
		if arg in WINDOW_ARGS:
			return false
	return true
