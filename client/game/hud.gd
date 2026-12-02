extends CanvasLayer
## The in-game HUD: health, weapons, the interact prompt, the vehicle we're
## in, the round clock, the kill feed, the scoreboard and the screen flash.
## It follows the scoreboard, round and kill messages itself; main.gd sets
## the rest each frame. Shown while joined.

const P := preload("res://net/protocol.gd")
const KILL_FEED_SECONDS := 4.0
## The screen flashes these colours when we're hit and when we heal.
const HURT_FLASH := Color(0.8, 0.0, 0.0, 0.35)
const HEAL_FLASH := Color(0.1, 0.8, 0.25, 0.25)
const HIGHLIGHT := Color(1.0, 0.9, 0.3)
## Looking through a sniper's scope, the screen goes black outside a circle
## whose radius is SCOPE_RADIUS of the screen's height, and darkens over
## SCOPE_RIM of the height inside its edge.
const SCOPE_RADIUS := 0.46
const SCOPE_RIM := 0.05
const SCOPE_SHADER := """
shader_type canvas_item;
uniform float radius;
uniform float rim;
uniform float amount;
void fragment() {
	vec2 size = 1.0 / SCREEN_PIXEL_SIZE;
	float r = length((SCREEN_UV - 0.5) * size) / size.y;
	float dark = max(smoothstep(radius - rim, radius, r) * 0.85, step(radius, r));
	COLOR = vec4(0.0, 0.0, 0.0, dark * amount);
}
"""

## Player names by ID. main.gd owns and fills this; it's shared, not copied.
var names := {}
## Hides everything but the kill feed. The demo turns it on.
var kill_feed_only := false:
	set(value):
		kill_feed_only = value
		_overlay.visible = not value
## Watching rather than playing: no health, weapons or crosshair, the score
## line has no "you", and what we're watching shows at the bottom. main.gd
## sets it when welcomed.
var spectating := false:
	set(value):
		spectating = value
		for label in [_health_label, _weapon_label, _crosshair]:
			label.visible = not value
		_watching_label.visible = value

var _scores: Array = []  # rows from the latest Scoreboard
var _phase := P.PHASE_PLAYING
var _phase_ends_at := 0
var _score_limit := 0
## The latest hit on each player, for the kill feed.
var _last_hit := {}  # player_id -> {headshot: bool, weapon: int}
## The red flash fading out, replaced by the next hit's.
var _flash_tween: Tween

var _root: Control
## Everything but the kill feed.
var _overlay: Control
var _stats: Label
var _health_label: Label
var _vehicle_label: Label
var _crosshair: Label
## Where a plane's guns point, which lags the crosshair while it turns.
var _gun_marker: Label
var _weapon_label: Label
var _prompt_label: Label
var _screen_flash: ColorRect
var _scope: ColorRect
var _death_label: Label
var _kill_feed: VBoxContainer
var _match_label: Label
var _watching_label: Label
var _banner: Label
var _scoreboard_panel: PanelContainer
var _scoreboard_grid: GridContainer


func _ready() -> void:
	_build()
	Net.welcomed.connect(func(_id: int) -> void: _root.show())
	Net.disconnected.connect(_on_disconnected)
	Net.shot_fired.connect(_on_shot_fired)
	Net.killed.connect(_on_killed)
	Net.scoreboard.connect(_on_scoreboard)
	Net.match_state.connect(_on_match_state)


## The round clock and score line for server tick `tick`, and the scoreboard
## while it's wanted.
func update(tick: int) -> void:
	var seconds := maxi(_phase_ends_at - tick, 0) / P.TICK_RATE
	var clock := "%d:%02d" % [seconds / 60, seconds % 60]
	var mine := 0
	var best := 0
	for row in _scores:
		if row.player_id == Net.player_id:
			mine = row.score
		best = maxi(best, row.score)
	if _phase == P.PHASE_INTERMISSION:
		_match_label.text = "next round in %s" % clock
	else:
		var limit := " / %d" % _score_limit if _score_limit > 0 else ""
		var you := "" if spectating else "    you %d" % mine
		_match_label.text = "%s%s    best %d%s" % [clock, you, best, limit]
	_scoreboard_panel.visible = _phase == P.PHASE_INTERMISSION or Input.is_action_pressed("scoreboard")


## What a spectator is watching, at the bottom of the screen.
func set_watching(text: String) -> void:
	_watching_label.text = text


## Our health, and the death message goes once we're `alive` again.
func set_health(health: int, alive: bool) -> void:
	_health_label.text = "%d HP" % health
	if alive:
		_death_label.hide()


## Both weapon slots of our predicted `state`, the one in hand marked, with
## the wait before a semi-automatic weapon can fire again.
func set_weapons(state) -> void:
	var lines := PackedStringArray()
	for i in 2:
		var w: int = state.weapons[i]
		var line: String = "-" if w == P.WEAPON_NONE else P.WEAPONS[w].name
		if w != P.WEAPON_NONE and state.cooldowns[i] > 0 and not P.WEAPONS[w].automatic:
			line += "  %.1f s" % (float(state.cooldowns[i]) / P.TICK_RATE)
		lines.append(("> " if i == state.active_slot else "  ") + line)
	_weapon_label.text = "\n".join(lines)


## What pressing interact would do, under the crosshair; "" for nothing.
func set_prompt(text: String) -> void:
	_prompt_label.visible = not text.is_empty()
	_prompt_label.text = text


## The vehicle we're in, as interpolation draws it, with its health, speed
## and our seat; {} when on foot. `reload` is the seconds until its gun can
## fire again, or below 0 to say nothing about it.
func set_vehicle(riding: Dictionary, driving: bool, reload := -1.0) -> void:
	_vehicle_label.visible = not riding.is_empty()
	if riding.is_empty():
		return
	_vehicle_label.text = "%s %d HP   %d km/h   %s" % [
		P.VEHICLES[riding.kind].name, riding.health, roundi(riding.vel.length() * 3.6),
		"driving" if driving else "passenger"]
	if reload > 0.0:
		_vehicle_label.text += "   reloading %.1f s" % reload
	elif reload == 0.0:
		_vehicle_label.text += "   ready to fire"


func set_stats(text: String) -> void:
	_stats.text = text


func show_crosshair(on: bool) -> void:
	_crosshair.visible = on


## Darkens the screen around a sniper's scope, `amount` of the way in (see
## camera_rig.gd's scope()).
func show_scope(amount: float) -> void:
	_scope.visible = amount > 0.0
	_scope.material.set_shader_parameter("amount", amount)


## Puts the gun marker at `at` on screen, or hides it when `on` is false.
func show_gun_marker(on: bool, at := Vector2.ZERO) -> void:
	_gun_marker.visible = on
	if on:
		_gun_marker.position = at - _gun_marker.size / 2


## Tints the screen `colour` and fades it out.
func flash(colour: Color) -> void:
	# A rifle hits again before the last flash has faded, and that fade
	# would keep setting the alpha over this one.
	if _flash_tween != null:
		_flash_tween.kill()
	_screen_flash.color = colour
	_flash_tween = create_tween()
	_flash_tween.tween_property(_screen_flash, "color:a", 0.0, 0.3)


func _on_disconnected() -> void:
	_root.hide()
	_scores.clear()
	_last_hit.clear()


func _on_shot_fired(_shooter: int, _origin: Vector3, _end: Vector3, hit: int, headshot: bool, weapon: int, _vehicle: int) -> void:
	if hit >= 0:
		_last_hit[hit] = {"headshot": headshot, "weapon": weapon}


## A line in the kill feed, and what killed us if it was us.
func _on_killed(killer: int, victim: int, cause: int) -> void:
	var line := Label.new()
	var killer_name: String = names.get(killer, "?")
	var victim_name: String = names.get(victim, "?")
	line.text = "%s killed %s" % [killer_name, victim_name]
	var last: Dictionary = _last_hit.get(victim, {})
	match cause:
		P.KILL_ROADKILL:
			line.text = "%s was roadkill" % victim_name if killer == victim else line.text + " (roadkill)"
		P.KILL_EXPLOSION:
			line.text = "%s blew up" % victim_name if killer == victim else line.text + " (explosion)"
		P.KILL_ROCKET:
			line.text = "%s blew themselves up" % victim_name if killer == victim else line.text + " (rocket)"
		P.KILL_BARREL:
			line.text = "%s stood too close to a barrel" % victim_name if killer == victim else line.text + " (barrel)"
		_:
			if not last.is_empty():
				line.text += " (%s%s)" % [P.WEAPONS[last.weapon].name, ", headshot" if last.headshot else ""]
	line.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	line.uppercase = true
	line.add_theme_font_size_override("font_size", 26)
	if killer == Net.player_id or victim == Net.player_id:
		line.add_theme_color_override("font_color", HIGHLIGHT)
	_kill_feed.add_child(line)
	get_tree().create_timer(KILL_FEED_SECONDS).timeout.connect(line.queue_free)
	if victim != Net.player_id:
		return
	var how := "killed by %s" % killer_name
	if cause == P.KILL_ROADKILL:
		how = "roadkill" if killer == victim else "run over by %s" % killer_name
	elif cause == P.KILL_EXPLOSION:
		how = "you blew up" if killer == victim else "blown up by %s" % killer_name
	elif cause == P.KILL_ROCKET:
		how = "your own rocket" if killer == victim else "killed by %s's rocket" % killer_name
	elif cause == P.KILL_BARREL:
		how = "a barrel" if killer == victim else "%s blew up a barrel next to you" % killer_name
	_death_label.text = "%s\nrespawning..." % how
	_death_label.show()


func _on_scoreboard(rows: Array) -> void:
	_scores = rows.duplicate()
	_scores.sort_custom(func(a, b): return a.score > b.score or (a.score == b.score and a.kills > b.kills))
	for child in _scoreboard_grid.get_children():
		child.queue_free()
	for header in ["player", "score", "kills", "deaths", "rating"]:
		_scoreboard_grid.add_child(_cell(header, true))
	for row in _scores:
		var me: bool = row.player_id == Net.player_id
		_scoreboard_grid.add_child(_cell(names.get(row.player_id, "player %d" % row.player_id), me))
		_scoreboard_grid.add_child(_cell(str(row.score), me))
		_scoreboard_grid.add_child(_cell(str(row.kills), me))
		_scoreboard_grid.add_child(_cell(str(row.deaths), me))
		_scoreboard_grid.add_child(_cell(str(row.rating) if row.rating > 0 else "-", me))


func _on_match_state(phase: int, ends_at_tick: int, score_limit: int, winner: int) -> void:
	_phase = phase
	_phase_ends_at = ends_at_tick
	_score_limit = score_limit
	if phase == P.PHASE_INTERMISSION:
		_banner.text = "draw" if winner < 0 else "%s wins the round" % names.get(winner, "?")
		_banner.show()
	else:
		_banner.hide()


func _build() -> void:
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.hide()
	add_child(_root)
	_overlay = Control.new()
	_overlay.set_anchors_preset(Control.PRESET_FULL_RECT)
	_overlay.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.add_child(_overlay)

	_screen_flash = ColorRect.new()
	_screen_flash.set_anchors_preset(Control.PRESET_FULL_RECT)
	_screen_flash.color = Color(HURT_FLASH, 0.0)
	_screen_flash.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_overlay.add_child(_screen_flash)

	var shader := Shader.new()
	shader.code = SCOPE_SHADER
	_scope = ColorRect.new()
	_scope.set_anchors_preset(Control.PRESET_FULL_RECT)
	_scope.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_scope.material = ShaderMaterial.new()
	_scope.material.shader = shader
	_scope.material.set_shader_parameter("radius", SCOPE_RADIUS)
	_scope.material.set_shader_parameter("rim", SCOPE_RIM)
	_scope.hide()
	_overlay.add_child(_scope)
	# Under the hurt flash, so a hit still shows around the scope.
	_overlay.move_child(_scope, 0)

	_stats = Label.new()
	_stats.position = Vector2(8, 8)
	_overlay.add_child(_stats)

	_crosshair = _centered_label("+")
	_overlay.add_child(_crosshair)
	_gun_marker = Label.new()
	_gun_marker.text = "( )"
	_gun_marker.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_gun_marker.hide()
	_overlay.add_child(_gun_marker)

	_death_label = _centered_label("")
	_death_label.add_theme_font_size_override("font_size", 32)
	_death_label.position.y -= 80
	_death_label.hide()
	_overlay.add_child(_death_label)

	_health_label = Label.new()
	_health_label.set_anchors_preset(Control.PRESET_BOTTOM_LEFT)
	_health_label.position += Vector2(16, -48)
	_health_label.add_theme_font_size_override("font_size", 28)
	_overlay.add_child(_health_label)

	_vehicle_label = Label.new()
	_vehicle_label.set_anchors_preset(Control.PRESET_BOTTOM_LEFT)
	_vehicle_label.position += Vector2(16, -84)
	_vehicle_label.add_theme_font_size_override("font_size", 22)
	_vehicle_label.hide()
	_overlay.add_child(_vehicle_label)

	_weapon_label = Label.new()
	_weapon_label.set_anchors_preset(Control.PRESET_BOTTOM_RIGHT)
	_weapon_label.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	_weapon_label.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_weapon_label.position += Vector2(-16, -16)
	_weapon_label.add_theme_font_size_override("font_size", 22)
	_overlay.add_child(_weapon_label)

	_prompt_label = _centered_label("")
	_prompt_label.add_theme_font_size_override("font_size", 20)
	_prompt_label.position.y += 60
	_prompt_label.hide()
	_overlay.add_child(_prompt_label)

	_match_label = Label.new()
	_match_label.set_anchors_preset(Control.PRESET_CENTER_TOP)
	_match_label.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_match_label.position.y = 8
	_match_label.add_theme_font_size_override("font_size", 22)
	_overlay.add_child(_match_label)

	_watching_label = Label.new()
	_watching_label.set_anchors_preset(Control.PRESET_CENTER_BOTTOM)
	_watching_label.grow_horizontal = Control.GROW_DIRECTION_BOTH
	_watching_label.grow_vertical = Control.GROW_DIRECTION_BEGIN
	_watching_label.position.y -= 16
	_watching_label.add_theme_font_size_override("font_size", 22)
	_watching_label.hide()
	_overlay.add_child(_watching_label)

	# The banner stacks over the scoreboard, so a full game's doesn't
	# cover it.
	var board_center := CenterContainer.new()
	board_center.set_anchors_preset(Control.PRESET_FULL_RECT)
	board_center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_overlay.add_child(board_center)
	var board_stack := VBoxContainer.new()
	board_stack.mouse_filter = Control.MOUSE_FILTER_IGNORE
	board_center.add_child(board_stack)
	_banner = Label.new()
	_banner.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_banner.add_theme_font_size_override("font_size", 40)
	_banner.add_theme_color_override("font_color", HIGHLIGHT)
	_banner.hide()
	board_stack.add_child(_banner)
	_scoreboard_panel = PanelContainer.new()
	_scoreboard_panel.hide()
	board_stack.add_child(_scoreboard_panel)
	_scoreboard_grid = GridContainer.new()
	_scoreboard_grid.columns = 5
	_scoreboard_panel.add_child(_scoreboard_grid)

	_kill_feed = VBoxContainer.new()
	_kill_feed.set_anchors_preset(Control.PRESET_TOP_RIGHT)
	_kill_feed.grow_horizontal = Control.GROW_DIRECTION_BEGIN
	_kill_feed.position += Vector2(-8, 8)
	_root.add_child(_kill_feed)


func _centered_label(text: String) -> Label:
	var label := Label.new()
	label.text = text
	label.set_anchors_preset(Control.PRESET_FULL_RECT)
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return label


func _cell(text: String, highlight: bool) -> Label:
	var label := Label.new()
	label.text = text
	label.custom_minimum_size.x = 90
	if highlight:
		label.add_theme_color_override("font_color", HIGHLIGHT)
	return label
