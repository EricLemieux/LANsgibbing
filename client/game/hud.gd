extends CanvasLayer
## The in-game HUD: health, weapons, the interact prompt, the vehicle we're
## in, the round clock and how the mode's objectives stand, the kill feed
## (objectives' news too), the scoreboard and the screen flash. It follows
## the scoreboard, round, kill and objective messages itself; main.gd sets
## the rest each frame. Shown while joined. It uses UiTheme's look: outlined
## monospace text, and see-through boxes for what sits in a corner. What's
## ours (kills, our scoreboard row) is yellow and marked with ">" too.

const P := preload("res://net/protocol.gd")
const UiTheme := preload("res://game/ui_theme.gd")
const Models := preload("res://game/models.gd")
const KILL_FEED_SECONDS := 4.0

## The countdown before a round has come to `seconds`.
signal counted(seconds: int)

## The screen flashes these colours when we're hit and when we heal.
const HURT_FLASH := Color(0.8, 0.0, 0.0, 0.35)
const HEAL_FLASH := Color(0.1, 0.8, 0.25, 0.25)
const HIGHLIGHT := UiTheme.YELLOW
## At or below this, the health bar and number turn red.
const LOW_HEALTH := 30
## Looking through a sniper's scope, the screen goes black outside a circle
## whose radius is SCOPE_RADIUS of the screen's height, and darkens over
## SCOPE_RIM of the height inside its edge. Its reticle is thin black lines
## across the whole circle, thickening into posts SCOPE_POST of the radius
## out from the middle, with a dot in the middle.
const SCOPE_RADIUS := 0.46
const SCOPE_RIM := 0.05
const SCOPE_POST := 0.45
const SCOPE_SHADER := """
shader_type canvas_item;
uniform float radius;
uniform float rim;
uniform float post;
uniform float amount;
void fragment() {
	vec2 size = 1.0 / SCREEN_PIXEL_SIZE;
	// In screen heights from the middle, and one pixel in those units.
	vec2 p = (SCREEN_UV - 0.5) * size / size.y;
	float px = 1.0 / size.y;
	float r = length(p);
	float dark = max(smoothstep(radius - rim, radius, r) * 0.85, step(radius, r));
	vec2 a = abs(p);
	float width = r > radius * post ? 4.0 * px : 0.75 * px;
	float line = 1.0 - smoothstep(width, width + px, min(a.x, a.y));
	float dot = 1.0 - smoothstep(2.5 * px, 3.5 * px, r);
	// The reticle comes in with the second half of the zoom.
	dark = max(dark, max(line, dot) * step(0.5, amount));
	COLOR = vec4(0.0, 0.0, 0.0, dark * amount);
}
"""

## Player names by ID. main.gd owns and fills this; it's shared, not copied.
var names := {}
## A player's colour by ID (main.gd `_colour_of`), for the kill feed's
## accents. Unset, the feed keeps the theme's.
var colour_of: Callable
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
		for part in [_health_box, _weapon_box, _crosshair]:
			part.visible = not value
		_watching_box.visible = value

var _scores: Array = []  # rows from the latest Scoreboard
var _team_scores: Array = []  # each team's score by team ID; empty outside team modes
## The mode, and its objectives as the newest snapshot has them (see
## Net.objectives).
var _mode := ""
var _turkey := -1
var _flags: Array = []
var _points: Array = []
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
var _health_box: PanelContainer
var _health_value: Label
var _health_bar: ProgressBar
## Whether health shows as low now, so the colours change only when it does.
var _health_low := false
var _vehicle_box: PanelContainer
var _vehicle_label: Label
var _crosshair: Label
## Where a plane's guns point, which lags the crosshair while it turns.
var _gun_marker: Label
var _weapon_box: PanelContainer
## One per weapon slot.
var _weapon_rows: Array[Label] = []
## Under the weapons: how many grenades we carry. Hidden when the game has
## none to throw.
var _grenade_row: Label
var _active_slot := -1
var _prompt_label: Label
var _screen_flash: ColorRect
var _scope: ColorRect
var _death_label: Label
var _kill_feed: VBoxContainer
var _match_label: Label
## How the objectives stand, small, under the round clock.
var _objective_label: RichTextLabel
var _match_box: PanelContainer
var _watching_box: PanelContainer
var _watching_label: Label
var _banner: Label
## The countdown's seconds: black, with a red and a blue copy offset behind.
var _countdown: Control
var _countdown_labels: Array[Label] = []
## The number the countdown shows, and the directions its red and blue
## copies drift apart in, picked again for each number.
var _countdown_shown := -1
var _countdown_dirs: Array[Vector2] = [Vector2.LEFT, Vector2.RIGHT]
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
	Net.map_loaded.connect(func(_map, mode: String) -> void: _mode = mode)
	Net.objectives.connect(_on_objectives)
	Net.objective_event.connect(_on_objective_event)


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
	elif _phase == P.PHASE_COUNTDOWN:
		_match_label.text = "get ready"
		_animate_countdown(maxi(_phase_ends_at - tick, 0))
	elif not _team_scores.is_empty():
		var limit := " / %d" % _score_limit if _score_limit > 0 else ""
		var teams := PackedStringArray()
		for team in _team_scores.size():
			teams.append("%s %d" % [P.TEAMS[team].name, _team_scores[team]])
		_match_label.text = "%s  ·  %s%s" % [clock, "  ·  ".join(teams), limit]
	else:
		var limit := " / %d" % _score_limit if _score_limit > 0 else ""
		var you := "" if spectating else "  ·  you %d" % mine
		_match_label.text = "%s%s  ·  best %d%s" % [clock, you, best, limit]
	var status := _objective_status() if _phase != P.PHASE_INTERMISSION else ""
	if status != _objective_label.text:
		_objective_label.text = status
	_objective_label.visible = not status.is_empty()
	_scoreboard_panel.visible = _phase == P.PHASE_INTERMISSION or Input.is_action_pressed("scoreboard")


## How the mode's objectives stand, for under the round clock, as BBCode:
## where each flag is, who holds each point, or who's the turkey, in the
## teams' colours. Empty in other modes.
func _objective_status() -> String:
	var parts := PackedStringArray()
	match _mode:
		"capture-the-flag":
			for i in mini(_flags.size(), Net.map.flags.size() if Net.map else 0):
				var flag: Dictionary = _flags[i]
				var team := _team_text(Net.map.flags[i].team, "%s flag" % P.TEAMS[Net.map.flags[i].team].name)
				if flag.carrier == Net.player_id and not spectating:
					parts.append("[color=#%s]you have the[/color] %s" % [UiTheme.YELLOW.to_html(false), team])
				elif flag.carrier >= 0:
					parts.append("%s %s" % [team, _esc(names.get(flag.carrier, "?"))])
				else:
					parts.append("%s %s" % [team, "home" if flag.home else "dropped"])
		"conquest":
			for i in _points.size():
				var point: Dictionary = _points[i]
				var text := _team_text(point.owner, _point_name(i))
				if point.capturer >= 0 and point.progress > 0.0:
					text += " " + _team_text(point.capturer, "%d%%" % roundi(point.progress * 100))
				parts.append(text)
		"turkey-hunt":
			if _turkey < 0:
				parts.append("no turkey yet")
			elif _turkey == Net.player_id and not spectating:
				parts.append("[color=#%s]you are the turkey[/color]" % UiTheme.YELLOW.to_html(false))
			else:
				parts.append("turkey %s" % _esc(names.get(_turkey, "?")))
	return "   ".join(parts)


## `text` in team `team`'s colour, lightened to read on the HUD, or muted
## for no team.
static func _team_text(team: int, text: String) -> String:
	var colour := UiTheme.MUTED if team < 0 else Models.colour(P.TEAMS[team].colour).lightened(0.3)
	return "[color=#%s]%s[/color]" % [colour.to_html(false), text]


static func _esc(text: String) -> String:
	return text.replace("[", "[lb]")


static func _point_name(i: int) -> String:
	return "ABCDEFGH"[i] if i < 8 else str(i + 1)


func _on_objectives(turkey: int, flags: Array, points: Array) -> void:
	_turkey = turkey
	_flags = flags
	_points = points


## A line in the kill feed for something that happened to an objective.
func _on_objective_event(kind: int, who: int, index: int) -> void:
	var who_name: String = names.get(who, "?")
	var flag := ""
	if Net.map != null and index < Net.map.flags.size():
		flag = P.TEAMS[Net.map.flags[index].team].name
	var text := ""
	match kind:
		P.OBJ_FLAG_TAKEN:
			text = "%s took the %s flag" % [who_name, flag]
		P.OBJ_FLAG_DROPPED:
			text = "%s dropped the %s flag" % [who_name, flag]
		P.OBJ_FLAG_RETURNED:
			text = "%s returned the %s flag" % [who_name, flag] if who >= 0 else "the %s flag went home" % flag
		P.OBJ_FLAG_CAPTURED:
			text = "%s captured the %s flag" % [who_name, flag]
		P.OBJ_POINT_CAPTURED:
			text = "%s team took %s" % [P.TEAMS[who].name, _point_name(index)]
		P.OBJ_TURKEY:
			text = "%s is the turkey" % who_name if who >= 0 else "nobody is the turkey"
		_:
			return
	var team_event := kind == P.OBJ_POINT_CAPTURED
	var mine := not team_event and who >= 0 and who == Net.player_id
	var accent = null
	if team_event:
		accent = team_colour(who)
	elif who >= 0 and colour_of.is_valid():
		accent = colour_of.call(who)
	_feed(text, mine, accent)


## Counts 10 down to 1, with 1 showing for the last second. Through each
## second the number grows as if coming at the screen, and its red and blue
## copies spread away from it.
func _animate_countdown(ticks_left: int) -> void:
	var shown := ceili(ticks_left / float(P.TICK_RATE))
	if shown != _countdown_shown:
		_countdown_shown = shown
		counted.emit(shown)
		# Roughly opposite ways, so the colours don't blend into one blur.
		var angle := randf() * TAU
		_countdown_dirs[0] = Vector2.from_angle(angle)
		_countdown_dirs[1] = Vector2.from_angle(angle + PI + randf_range(-1.0, 1.0))
		for label in _countdown_labels:
			label.text = str(shown)
	# 0 as the number appears, 1 as it's replaced.
	var t := 1.0 - (ticks_left - (shown - 1) * P.TICK_RATE) / float(P.TICK_RATE)
	var size := _countdown.size
	for i in _countdown_labels.size():
		var label := _countdown_labels[i]
		label.size = size
		label.pivot_offset = size / 2
		label.scale = Vector2.ONE * lerpf(0.35, 1.8, t)
		var spread := 4.0 + 90.0 * t
		label.position = _countdown_dirs[i] * spread if i < 2 else Vector2.ZERO
		# The black number fades in at the start; the colours fade out as they spread.
		var colour := label.get_theme_color("font_color")
		colour.a = minf(t * 6.0, 1.0) if i == 2 else 0.55 * (1.0 - t * 0.6)
		label.add_theme_color_override("font_color", colour)


## What a spectator is watching, at the bottom of the screen.
func set_watching(text: String) -> void:
	_watching_label.text = text


## Our health, and the death message goes once we're `alive` again.
func set_health(health: int, alive: bool) -> void:
	_health_value.text = str(health)
	_health_bar.value = health
	var low := health <= LOW_HEALTH
	if low != _health_low:
		_health_low = low
		_health_value.add_theme_color_override("font_color", UiTheme.DANGER if low else UiTheme.FG)
		var fill := UiTheme.box(UiTheme.DANGER if low else UiTheme.OK, Color.TRANSPARENT, Vector4.ZERO, Vector2.ZERO)
		_health_bar.add_theme_stylebox_override("fill", fill)
	if alive:
		_death_label.hide()


## Both weapon slots of our predicted `state`, the one in hand marked, with
## rounds in the clip and spare, and the wait before a semi-automatic weapon
## can fire again or the one in hand finishes reloading. Then the grenades
## carried, while there are any or the map has grenade spawners.
func set_weapons(state) -> void:
	var grenades: bool = state.grenades > 0 or (Net.map != null and Net.map.weapons.any(func(s): return s.weapon == P.WEAPON_GRENADE))
	_grenade_row.visible = grenades
	_grenade_row.text = "  grenades  %d" % state.grenades
	for i in 2:
		var w: int = state.weapons[i]
		var line: String = "-" if w == P.WEAPON_NONE else P.WEAPONS[w].name
		if w != P.WEAPON_NONE:
			line += "  %d / %d" % [state.clip[i], state.spare[i]]
		if w != P.WEAPON_NONE and i == state.active_slot and state.reload > 0:
			line += "  reloading %.1f s" % (float(state.reload) / P.TICK_RATE)
		elif w != P.WEAPON_NONE and state.cooldowns[i] > 0 and not P.WEAPONS[w].automatic:
			line += "  %.1f s" % (float(state.cooldowns[i]) / P.TICK_RATE)
		_weapon_rows[i].text = ("> " if i == state.active_slot else "  ") + line
	if state.active_slot != _active_slot:
		_active_slot = state.active_slot
		for i in 2:
			_weapon_rows[i].add_theme_color_override("font_color", UiTheme.CYAN if i == _active_slot else UiTheme.MUTED)


## What pressing interact would do, under the crosshair; "" for nothing.
func set_prompt(text: String) -> void:
	_prompt_label.visible = not text.is_empty()
	_prompt_label.text = text


## The vehicle we're in, as interpolation draws it, with its health, speed
## and our seat; {} when on foot. `reload` is the seconds until its gun can
## fire again, or below 0 to say nothing about it.
func set_vehicle(riding: Dictionary, driving: bool, reload := -1.0) -> void:
	_vehicle_box.visible = not riding.is_empty()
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


## Shows or hides the round clock and score line. The demo hides it.
func show_match(on: bool) -> void:
	_match_box.visible = on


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
	_turkey = -1
	_flags = []
	_points = []


func _on_shot_fired(_shooter: int, _origin: Vector3, _end: Vector3, hit: int, headshot: bool, weapon: int, _vehicle: int) -> void:
	if hit >= 0:
		_last_hit[hit] = {"headshot": headshot, "weapon": weapon}


## A line in the kill feed, and what killed us if it was us.
func _on_killed(killer: int, victim: int, cause: int) -> void:
	var killer_name: String = names.get(killer, "?")
	var victim_name: String = names.get(victim, "?")
	var text := "%s killed %s" % [killer_name, victim_name]
	var last: Dictionary = _last_hit.get(victim, {})
	match cause:
		P.KILL_ROADKILL:
			text = "%s was roadkill" % victim_name if killer == victim else text + " (roadkill)"
		P.KILL_EXPLOSION:
			text = "%s blew up" % victim_name if killer == victim else text + " (explosion)"
		P.KILL_ROCKET:
			text = "%s blew themselves up" % victim_name if killer == victim else text + " (rocket)"
		P.KILL_BARREL:
			text = "%s stood too close to a barrel" % victim_name if killer == victim else text + " (barrel)"
		P.KILL_GRENADE:
			text = "%s held on to a grenade" % victim_name if killer == victim else text + " (grenade)"
		_:
			if not last.is_empty():
				text += " (%s%s)" % [P.WEAPONS[last.weapon].name, ", headshot" if last.headshot else ""]
	var mine := killer == Net.player_id or victim == Net.player_id
	# The accent is the killer's colour (the victim's for a death of their
	# own), so a run of kills shows as a run of one colour.
	var accent = colour_of.call(victim if killer == victim or killer < 0 else killer) if colour_of.is_valid() else null
	_feed(text, mine, accent)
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
	elif cause == P.KILL_GRENADE:
		how = "your own grenade" if killer == victim else "killed by %s's grenade" % killer_name
	_death_label.text = "%s\nrespawning..." % how
	_death_label.show()


## Adds `text` to the kill feed for KILL_FEED_SECONDS: yellow and marked if
## it's `mine`, with its border in `accent` (a Color) if given.
func _feed(text: String, mine: bool, accent) -> void:
	var line := Label.new()
	line.text = text
	line.theme_type_variation = "HudLabel"
	line.uppercase = true
	line.add_theme_font_size_override("font_size", 20)
	var chip := PanelContainer.new()
	chip.theme_type_variation = "HudChip"
	chip.size_flags_horizontal = Control.SIZE_SHRINK_END
	if mine:
		line.text = "> " + line.text
		line.add_theme_color_override("font_color", HIGHLIGHT)
		chip.theme_type_variation = "HudChipHot"
	chip.add_child(line)
	_kill_feed.add_child(chip)
	if accent != null:
		# Only in the tree does the chip see the HUD's theme.
		var style := chip.get_theme_stylebox("panel").duplicate() as StyleBoxFlat
		if style:
			style.border_color = accent
			chip.add_theme_stylebox_override("panel", style)
	get_tree().create_timer(KILL_FEED_SECONDS).timeout.connect(chip.queue_free)


## In a team mode, rows go under their team's name and score.
func _on_scoreboard(rows: Array, teams: Array) -> void:
	_scores = rows.duplicate()
	_team_scores = teams.duplicate()
	_scores.sort_custom(func(a, b):
		if a.team != b.team:
			return a.team < b.team
		return a.score > b.score or (a.score == b.score and a.kills > b.kills))
	for child in _scoreboard_grid.get_children():
		child.queue_free()
	for header in ["player", "score", "kills", "deaths", "rating"]:
		var label := _cell(header.to_upper(), false, header != "player")
		label.theme_type_variation = "Caption"
		_scoreboard_grid.add_child(label)
	var team := -1
	for row in _scores:
		if row.team != team and row.team >= 0 and row.team < _team_scores.size():
			team = row.team
			var colour := team_colour(team)
			for text in [("%s team" % P.TEAMS[team].name).to_upper(), str(_team_scores[team]), "", "", ""]:
				var label := _cell(text, false, text != "" and text[0].is_valid_int())
				label.add_theme_color_override("font_color", colour)
				_scoreboard_grid.add_child(label)
		var me: bool = row.player_id == Net.player_id
		var player_name: String = names.get(row.player_id, "player %d" % row.player_id)
		_scoreboard_grid.add_child(_cell(("> " if me else "") + player_name, me, false))
		_scoreboard_grid.add_child(_cell(str(row.score), me, true))
		_scoreboard_grid.add_child(_cell(str(row.kills), me, true))
		_scoreboard_grid.add_child(_cell(str(row.deaths), me, true))
		_scoreboard_grid.add_child(_cell(str(row.rating) if row.rating > 0 else "-", me, true))


func _on_match_state(phase: int, ends_at_tick: int, score_limit: int, winner: int, winning_team: int) -> void:
	_phase = phase
	_phase_ends_at = ends_at_tick
	_score_limit = score_limit
	if phase == P.PHASE_INTERMISSION:
		if winning_team >= 0:
			_banner.text = "%s team wins the round" % P.TEAMS[winning_team].name
		else:
			_banner.text = "draw" if winner < 0 else "%s wins the round" % names.get(winner, "?")
		_banner.show()
	else:
		_banner.hide()
	_countdown.visible = phase == P.PHASE_COUNTDOWN


func _build() -> void:
	_root = Control.new()
	_root.set_anchors_preset(Control.PRESET_FULL_RECT)
	_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_root.theme = UiTheme.theme()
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
	_scope.material.set_shader_parameter("post", SCOPE_POST)
	_scope.hide()
	_overlay.add_child(_scope)
	# Under the hurt flash, so a hit still shows around the scope.
	_overlay.move_child(_scope, 0)

	_stats = Label.new()
	_stats.theme_type_variation = "HudLabel"
	_stats.add_theme_font_size_override("font_size", 14)
	_stats.position = Vector2(8, 8)
	_overlay.add_child(_stats)

	_crosshair = _centered_label("+")
	_crosshair.add_theme_font_size_override("font_size", 26)
	_overlay.add_child(_crosshair)
	_gun_marker = Label.new()
	_gun_marker.theme_type_variation = "HudLabel"
	_gun_marker.text = "( )"
	_gun_marker.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_gun_marker.hide()
	_overlay.add_child(_gun_marker)

	_death_label = _centered_label("")
	_death_label.add_theme_font_size_override("font_size", 32)
	_death_label.add_theme_color_override("font_color", UiTheme.DANGER)
	_death_label.position.y -= 80
	_death_label.hide()
	_overlay.add_child(_death_label)

	# Bottom left: the vehicle we're in over our health.
	var left := VBoxContainer.new()
	left.mouse_filter = Control.MOUSE_FILTER_IGNORE
	left.add_theme_constant_override("separation", 6)
	_corner(left, Control.PRESET_BOTTOM_LEFT)
	_vehicle_label = Label.new()
	_vehicle_label.theme_type_variation = "HudLabel"
	_vehicle_label.uppercase = true
	_vehicle_box = _chip(_vehicle_label)
	_vehicle_box.hide()
	left.add_child(_vehicle_box)
	var health := VBoxContainer.new()
	health.add_theme_constant_override("separation", 0)
	var caption := Label.new()
	caption.theme_type_variation = "Caption"
	caption.text = "HEALTH"
	health.add_child(caption)
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 12)
	health.add_child(row)
	_health_value = Label.new()
	_health_value.theme_type_variation = "HudLabel"
	_health_value.add_theme_font_size_override("font_size", 36)
	_health_value.custom_minimum_size.x = 72
	row.add_child(_health_value)
	_health_bar = ProgressBar.new()
	_health_bar.max_value = P.MAX_HEALTH
	_health_bar.show_percentage = false
	_health_bar.custom_minimum_size = Vector2(180, 12)
	_health_bar.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	row.add_child(_health_bar)
	_health_box = _chip(health)
	_health_box.size_flags_horizontal = Control.SIZE_SHRINK_BEGIN
	left.add_child(_health_box)
	_overlay.add_child(left)

	# Bottom right: both weapon slots.
	var weapons := VBoxContainer.new()
	weapons.add_theme_constant_override("separation", 0)
	var weapons_caption := Label.new()
	weapons_caption.theme_type_variation = "Caption"
	weapons_caption.text = "WEAPONS"
	weapons.add_child(weapons_caption)
	for i in 2:
		var slot := Label.new()
		slot.theme_type_variation = "HudLabel"
		slot.uppercase = true
		slot.add_theme_font_size_override("font_size", 22)
		slot.custom_minimum_size.x = 320
		weapons.add_child(slot)
		_weapon_rows.append(slot)
	_grenade_row = Label.new()
	_grenade_row.theme_type_variation = "HudLabel"
	_grenade_row.uppercase = true
	_grenade_row.add_theme_font_size_override("font_size", 22)
	_grenade_row.add_theme_color_override("font_color", UiTheme.MUTED)
	_grenade_row.hide()
	weapons.add_child(_grenade_row)
	_weapon_box = _chip(weapons)
	_corner(_weapon_box, Control.PRESET_BOTTOM_RIGHT)
	_overlay.add_child(_weapon_box)

	_prompt_label = _centered_label("")
	_prompt_label.add_theme_font_size_override("font_size", 20)
	_prompt_label.add_theme_color_override("font_color", UiTheme.CYAN)
	_prompt_label.position.y += 60
	_prompt_label.hide()
	_overlay.add_child(_prompt_label)

	_match_label = Label.new()
	_match_label.theme_type_variation = "HudLabel"
	_match_label.uppercase = true
	_match_label.add_theme_font_size_override("font_size", 22)
	_match_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_objective_label = RichTextLabel.new()
	_objective_label.bbcode_enabled = true
	_objective_label.fit_content = true
	_objective_label.autowrap_mode = TextServer.AUTOWRAP_OFF
	_objective_label.scroll_active = false
	_objective_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_objective_label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_objective_label.add_theme_font_override("normal_font", UiTheme.mono())
	_objective_label.add_theme_font_size_override("normal_font_size", 16)
	_objective_label.add_theme_color_override("default_color", UiTheme.MUTED)
	_objective_label.add_theme_color_override("font_outline_color", Color(UiTheme.BG, 0.9))
	_objective_label.add_theme_constant_override("outline_size", 4)
	_objective_label.hide()
	var match_lines := VBoxContainer.new()
	match_lines.add_theme_constant_override("separation", 0)
	match_lines.add_child(_match_label)
	match_lines.add_child(_objective_label)
	_match_box = _chip(match_lines)
	_corner(_match_box, Control.PRESET_CENTER_TOP)
	_overlay.add_child(_match_box)

	_watching_label = Label.new()
	_watching_label.theme_type_variation = "HudLabel"
	_watching_label.add_theme_font_size_override("font_size", 22)
	_watching_box = _chip(_watching_label)
	_corner(_watching_box, Control.PRESET_CENTER_BOTTOM)
	_watching_box.hide()
	_overlay.add_child(_watching_box)

	# The banner stacks over the scoreboard, so a full game's doesn't
	# cover it.
	var board_center := CenterContainer.new()
	board_center.set_anchors_preset(Control.PRESET_FULL_RECT)
	board_center.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_overlay.add_child(board_center)
	var board_stack := VBoxContainer.new()
	board_stack.mouse_filter = Control.MOUSE_FILTER_IGNORE
	board_stack.add_theme_constant_override("separation", 12)
	board_center.add_child(board_stack)
	_countdown = Control.new()
	_countdown.set_anchors_preset(Control.PRESET_FULL_RECT)
	_countdown.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_countdown.hide()
	_overlay.add_child(_countdown)
	var bold := SystemFont.new()
	bold.font_names = UiTheme.mono().base_font.font_names
	bold.font_weight = 900
	# Back to front: red, blue, then black on top. _animate_countdown moves,
	# scales and fades them.
	for layer in [Color.RED, Color(0, 0.4, 1), Color.BLACK]:
		var label := Label.new()
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
		label.add_theme_font_override("font", bold)
		# Drawn this big and scaled down, so it stays sharp at full size.
		label.add_theme_font_size_override("font_size", 360)
		label.add_theme_color_override("font_color", layer)
		_countdown.add_child(label)
		_countdown_labels.append(label)
	_banner = Label.new()
	_banner.theme_type_variation = "Title"
	_banner.uppercase = true
	_banner.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_banner.add_theme_font_size_override("font_size", 44)
	_banner.add_theme_color_override("font_outline_color", Color(UiTheme.BG, 0.9))
	_banner.add_theme_constant_override("outline_size", 8)
	_banner.hide()
	board_stack.add_child(_banner)
	_scoreboard_panel = PanelContainer.new()
	_scoreboard_panel.hide()
	board_stack.add_child(_scoreboard_panel)
	var board := VBoxContainer.new()
	board.add_theme_constant_override("separation", 10)
	_scoreboard_panel.add_child(board)
	var heading := Label.new()
	heading.theme_type_variation = "Heading"
	heading.text = "> SCOREBOARD"
	board.add_child(heading)
	_scoreboard_grid = GridContainer.new()
	_scoreboard_grid.columns = 5
	_scoreboard_grid.add_theme_constant_override("h_separation", 24)
	_scoreboard_grid.add_theme_constant_override("v_separation", 6)
	board.add_child(_scoreboard_grid)

	_kill_feed = VBoxContainer.new()
	_kill_feed.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_kill_feed.add_theme_constant_override("separation", 4)
	_corner(_kill_feed, Control.PRESET_TOP_RIGHT, 8)
	_root.add_child(_kill_feed)


## Anchors `control` to a corner or edge `margin` pixels in, growing away
## from it as its content does.
func _corner(control: Control, preset: Control.LayoutPreset, margin := 16) -> void:
	control.set_anchors_and_offsets_preset(preset, Control.PRESET_MODE_MINSIZE, margin)
	match preset:
		Control.PRESET_BOTTOM_LEFT:
			control.grow_vertical = Control.GROW_DIRECTION_BEGIN
		Control.PRESET_BOTTOM_RIGHT:
			control.grow_horizontal = Control.GROW_DIRECTION_BEGIN
			control.grow_vertical = Control.GROW_DIRECTION_BEGIN
		Control.PRESET_TOP_RIGHT:
			control.grow_horizontal = Control.GROW_DIRECTION_BEGIN
		Control.PRESET_CENTER_TOP:
			control.grow_horizontal = Control.GROW_DIRECTION_BOTH
		Control.PRESET_CENTER_BOTTOM:
			control.grow_horizontal = Control.GROW_DIRECTION_BOTH
			control.grow_vertical = Control.GROW_DIRECTION_BEGIN


## A see-through HUD box around `content`.
func _chip(content: Control) -> PanelContainer:
	var chip := PanelContainer.new()
	chip.theme_type_variation = "HudChip"
	chip.mouse_filter = Control.MOUSE_FILTER_IGNORE
	chip.add_child(content)
	return chip


func _centered_label(text: String) -> Label:
	var label := Label.new()
	label.theme_type_variation = "HudLabel"
	label.text = text
	label.set_anchors_preset(Control.PRESET_FULL_RECT)
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	label.mouse_filter = Control.MOUSE_FILTER_IGNORE
	return label


## A team's colour lightened for text on the HUD's dark panels.
static func team_colour(team: int) -> Color:
	return Models.colour(P.TEAMS[team].colour).lightened(0.35)


func _cell(text: String, highlight: bool, number: bool) -> Label:
	var label := Label.new()
	label.text = text
	label.custom_minimum_size.x = 80 if number else 200
	if number:
		label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	if highlight:
		label.add_theme_color_override("font_color", HIGHLIGHT)
	return label
