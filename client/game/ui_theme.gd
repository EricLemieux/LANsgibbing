extends RefCounted
## The look the menus and the HUD share, the same as the server's web admin:
## neon cyan and pink on near-black, monospace headings and buttons, square
## corners with the bottom right cut off, and a thick yellow ring on whatever
## has keyboard or gamepad focus. Every text colour keeps at least 4.5:1
## contrast on the panels it sits on, and HUD text has a dark outline so it
## reads over any map.
##
## A Theme only reaches Controls through Control parents, and each part's
## root sits under a CanvasLayer, so the menu, Escape menu and HUD each set
## `theme = UiTheme.theme()` on their root. Variations, by
## `theme_type_variation`:
##   Title, Heading, Caption, Muted    labels
##   HudLabel                          outlined HUD text
##   PrimaryButton, DangerButton       the main action, and leaving or quitting
##   FieldButton                       a value to change (bindings, colour)
##   HudChip, HudChipHot               see-through HUD boxes; Hot for ours

const BG := Color("07070d")
const PANEL := Color("10101c")
const RAISED := Color("191930")
const FG := Color("e8e8f2")
const MUTED := Color("a3a3c2")
const LINE := Color("2e2e4d")
const CYAN := Color("00e5ff")
const PINK := Color("ff4fa3")
const OK := Color("3dffa2")
const DANGER := Color("ff5c7a")
const YELLOW := Color("f5e000")
## Pixels cut off the bottom-right corner of panels.
const CUT := 10
const GRID_SHADER := """
shader_type canvas_item;
uniform vec4 bg : source_color;
uniform vec4 line : source_color;
void fragment() {
	vec2 on = step(mod(FRAGCOORD.xy, 32.0), vec2(1.0));
	COLOR = mix(bg, line, max(on.x, on.y));
}
"""

static var _theme: Theme
static var _mono: Font


static func theme() -> Theme:
	if _theme == null:
		_theme = _build()
	return _theme


## A monospace system font with a little space between letters, or Godot's
## own font where none of these is installed.
static func mono() -> Font:
	if _mono == null:
		var system := SystemFont.new()
		system.font_names = PackedStringArray([
			"JetBrains Mono", "Cascadia Mono", "Consolas", "DejaVu Sans Mono", "Liberation Mono", "Menlo", "monospace"])
		var spaced := FontVariation.new()
		spaced.base_font = system
		spaced.spacing_glyph = 1
		_mono = spaced
	return _mono


## The admin page's background: a faint cyan grid on near-black.
static func grid_background() -> ColorRect:
	var shader := Shader.new()
	shader.code = GRID_SHADER
	var rect := ColorRect.new()
	rect.set_anchors_preset(Control.PRESET_FULL_RECT)
	rect.material = ShaderMaterial.new()
	rect.material.shader = shader
	rect.material.set_shader_parameter("bg", BG)
	rect.material.set_shader_parameter("line", BG.lerp(CYAN, 0.07))
	return rect


## A flat box. `sides` is the border width left, top, right, bottom; `cut`
## chamfers the bottom-right corner.
static func box(bg: Color, border := Color.TRANSPARENT, sides := Vector4.ZERO, margin := Vector2(12, 8), cut := 0) -> StyleBoxFlat:
	var b := StyleBoxFlat.new()
	b.bg_color = bg
	b.border_color = border
	b.border_width_left = int(sides.x)
	b.border_width_top = int(sides.y)
	b.border_width_right = int(sides.z)
	b.border_width_bottom = int(sides.w)
	b.content_margin_left = margin.x
	b.content_margin_right = margin.x
	b.content_margin_top = margin.y
	b.content_margin_bottom = margin.y
	if cut > 0:
		b.corner_radius_bottom_right = cut
		b.corner_detail = 1
	return b


## The focus ring, drawn just outside the control.
static func _ring(colour: Color) -> StyleBoxFlat:
	var b := box(Color.TRANSPARENT, colour, Vector4(3, 3, 3, 3))
	b.draw_center = false
	b.set_expand_margin_all(3)
	return b


## A check box's square, filled for checked.
static func _check_icon(checked: bool) -> ImageTexture:
	var image := Image.create(20, 20, false, Image.FORMAT_RGBA8)
	var edge := CYAN if checked else MUTED
	image.fill_rect(Rect2i(1, 1, 18, 18), edge)
	image.fill_rect(Rect2i(3, 3, 14, 14), BG)
	if checked:
		image.fill_rect(Rect2i(5, 5, 10, 10), CYAN)
	return ImageTexture.create_from_image(image)


static func _button(t: Theme, type: String, base: String, fg: Color, edge: Color, fill: Color, on_fill: Color, ring := YELLOW) -> void:
	if not base.is_empty():
		t.set_type_variation(type, base)
	var all := Vector4(1, 1, 1, 1)
	var margin := Vector2(16, 8)
	t.set_stylebox("normal", type, box(fill, edge, all, margin))
	t.set_stylebox("hover", type, box(on_fill, on_fill, all, margin))
	t.set_stylebox("pressed", type, box(on_fill.darkened(0.2), on_fill, all, margin))
	t.set_stylebox("hover_pressed", type, box(on_fill, on_fill, all, margin))
	t.set_stylebox("disabled", type, box(Color.TRANSPARENT, LINE, all, margin))
	t.set_stylebox("focus", type, _ring(ring))
	var on_colour := BG if on_fill.get_luminance() > 0.4 else FG
	t.set_color("font_color", type, fg)
	t.set_color("font_focus_color", type, fg)
	t.set_color("font_hover_color", type, on_colour)
	t.set_color("font_pressed_color", type, on_colour)
	t.set_color("font_hover_pressed_color", type, on_colour)
	t.set_color("font_disabled_color", type, MUTED)
	t.set_color("icon_normal_color", type, fg)
	t.set_color("icon_hover_color", type, on_colour)


static func _build() -> Theme:
	var t := Theme.new()
	t.default_font_size = 18
	var mono := mono()

	t.set_color("font_color", "Label", FG)
	t.set_type_variation("Title", "Label")
	t.set_font("font", "Title", mono)
	t.set_font_size("font_size", "Title", 34)
	t.set_color("font_color", "Title", CYAN)
	t.set_color("font_shadow_color", "Title", PINK)
	t.set_constant("shadow_offset_x", "Title", 2)
	t.set_constant("shadow_offset_y", "Title", 0)
	t.set_type_variation("Heading", "Label")
	t.set_font("font", "Heading", mono)
	t.set_font_size("font_size", "Heading", 18)
	t.set_color("font_color", "Heading", PINK)
	t.set_type_variation("Caption", "Label")
	t.set_font("font", "Caption", mono)
	t.set_font_size("font_size", "Caption", 14)
	t.set_color("font_color", "Caption", MUTED)
	t.set_type_variation("Muted", "Label")
	t.set_color("font_color", "Muted", MUTED)
	t.set_type_variation("HudLabel", "Label")
	t.set_font("font", "HudLabel", mono)
	t.set_color("font_color", "HudLabel", FG)
	t.set_color("font_outline_color", "HudLabel", Color(BG, 0.9))
	t.set_constant("outline_size", "HudLabel", 6)

	var panel := box(Color(PANEL, 0.97), CYAN, Vector4(0, 2, 0, 0), Vector2(20, 16), CUT)
	t.set_stylebox("panel", "PanelContainer", panel)
	t.set_type_variation("HudChip", "PanelContainer")
	t.set_stylebox("panel", "HudChip", box(Color(BG, 0.75), CYAN, Vector4(3, 0, 0, 0), Vector2(12, 6), CUT))
	t.set_type_variation("HudChipHot", "PanelContainer")
	t.set_stylebox("panel", "HudChipHot", box(Color(BG, 0.75), YELLOW, Vector4(3, 0, 0, 0), Vector2(12, 6), CUT))

	for type in ["Button", "OptionButton", "ColorPickerButton", "CheckBox", "TabContainer"]:
		t.set_font("font", type, mono)
	_button(t, "Button", "", CYAN, CYAN, Color.TRANSPARENT, CYAN)
	_button(t, "PrimaryButton", "Button", BG, YELLOW, YELLOW, YELLOW.lightened(0.3), FG)
	_button(t, "DangerButton", "Button", DANGER, DANGER, Color.TRANSPARENT, DANGER)
	_button(t, "FieldButton", "Button", FG, LINE, BG, RAISED)
	_button(t, "OptionButton", "", FG, LINE, BG, RAISED)
	_button(t, "ColorPickerButton", "", FG, LINE, BG, RAISED)
	t.set_stylebox("hover", "FieldButton", box(RAISED, CYAN, Vector4(1, 1, 1, 1), Vector2(16, 8)))
	t.set_stylebox("hover", "OptionButton", box(RAISED, CYAN, Vector4(1, 1, 1, 1), Vector2(16, 8)))

	# CheckBox is a Button, so it would take Button's boxes without these.
	var bare := StyleBoxEmpty.new()
	bare.set_content_margin_all(4)
	for state in ["normal", "hover", "pressed", "hover_pressed", "disabled"]:
		t.set_stylebox(state, "CheckBox", bare)
	t.set_stylebox("focus", "CheckBox", _ring(YELLOW))
	t.set_icon("unchecked", "CheckBox", _check_icon(false))
	t.set_icon("checked", "CheckBox", _check_icon(true))
	t.set_constant("h_separation", "CheckBox", 10)
	for colour in ["font_color", "font_pressed_color", "font_focus_color"]:
		t.set_color(colour, "CheckBox", FG)
	for colour in ["font_hover_color", "font_hover_pressed_color"]:
		t.set_color(colour, "CheckBox", CYAN)

	var field := box(BG, LINE, Vector4(1, 1, 1, 1), Vector2(10, 8))
	t.set_stylebox("normal", "LineEdit", field)
	t.set_stylebox("focus", "LineEdit", _ring(YELLOW))
	t.set_stylebox("read_only", "LineEdit", field)
	t.set_color("font_color", "LineEdit", FG)
	t.set_color("font_placeholder_color", "LineEdit", MUTED)
	t.set_color("caret_color", "LineEdit", CYAN)
	t.set_color("selection_color", "LineEdit", Color(CYAN, 0.35))

	t.set_stylebox("panel", "TabContainer", box(BG, LINE, Vector4(1, 0, 1, 1), Vector2(14, 12)))
	t.set_stylebox("tabbar_background", "TabContainer", StyleBoxEmpty.new())
	t.set_stylebox("tab_selected", "TabContainer", box(BG, PINK, Vector4(0, 2, 0, 0), Vector2(14, 8)))
	t.set_stylebox("tab_unselected", "TabContainer", box(Color.TRANSPARENT, Color.TRANSPARENT, Vector4(0, 2, 0, 0), Vector2(14, 8)))
	t.set_stylebox("tab_hovered", "TabContainer", box(RAISED, CYAN, Vector4(0, 2, 0, 0), Vector2(14, 8)))
	t.set_stylebox("tab_focus", "TabContainer", _ring(YELLOW))
	t.set_color("font_selected_color", "TabContainer", CYAN)
	t.set_color("font_unselected_color", "TabContainer", MUTED)
	t.set_color("font_hovered_color", "TabContainer", FG)
	t.set_font_size("font_size", "TabContainer", 16)

	t.set_stylebox("slider", "HSlider", box(LINE, Color.TRANSPARENT, Vector4.ZERO, Vector2(0, 2)))
	t.set_stylebox("grabber_area", "HSlider", box(CYAN, Color.TRANSPARENT, Vector4.ZERO, Vector2(0, 2)))
	t.set_stylebox("grabber_area_highlight", "HSlider", box(CYAN, Color.TRANSPARENT, Vector4.ZERO, Vector2(0, 2)))
	t.set_stylebox("focus", "HSlider", _ring(YELLOW))

	t.set_stylebox("scroll", "VScrollBar", box(Color(BG, 0.6), Color.TRANSPARENT, Vector4.ZERO, Vector2(4, 0)))
	for state in ["grabber", "grabber_highlight", "grabber_pressed"]:
		var colour := Color(CYAN, 0.5) if state == "grabber" else CYAN
		t.set_stylebox(state, "VScrollBar", box(colour, Color.TRANSPARENT, Vector4.ZERO, Vector2(4, 0)))

	t.set_stylebox("panel", "PopupMenu", box(PANEL, CYAN, Vector4(1, 1, 1, 1), Vector2(6, 6)))
	t.set_stylebox("hover", "PopupMenu", box(RAISED, CYAN, Vector4(3, 0, 0, 0), Vector2(8, 4)))
	t.set_color("font_color", "PopupMenu", FG)
	t.set_color("font_hover_color", "PopupMenu", CYAN)
	t.set_color("font_disabled_color", "PopupMenu", MUTED)
	t.set_stylebox("panel", "TooltipPanel", box(PANEL, LINE, Vector4(1, 1, 1, 1), Vector2(10, 6)))
	t.set_color("font_color", "TooltipLabel", FG)

	t.set_stylebox("background", "ProgressBar", box(Color(BG, 0.8), LINE, Vector4(1, 1, 1, 1), Vector2.ZERO))
	t.set_stylebox("fill", "ProgressBar", box(OK, Color.TRANSPARENT, Vector4.ZERO, Vector2.ZERO))
	return t
