extends Node3D
## The map as drawn: floor, boxes and hulls (decoration too), weapon spawner
## pads with the weapon each holds turning above it, health packs, barrels and lights. build() replaces it all
## for a new map. main.gd puts vehicle models here too, so they go with the map.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## How fast pickups turn, in radians per second.
const SPIN := 1.5
## How wide a square of merged map boxes is on X and Z, in metres. Each one
## is culled on its own.
const CHUNK := 32.0
## A light with no colour of its own is a warm lamp.
const LIGHT_COLOUR := Color(1.0, 0.82, 0.6)
const BULB_RADIUS := 0.12

## What each weapon spawner holds (P.WEAPON_NONE when empty), from the
## server, in map order.
var pickups: Array = []
var _pickup_nodes: Array[Node3D] = []
## Each health pack's plus, shown while the server says it's there.
var _health_nodes: Array[Node3D] = []
## Each barrel, shown while the server says it's there.
var _barrel_nodes: Array[Node3D] = []


func _ready() -> void:
	Net.pickups.connect(_on_pickups)
	Net.disconnected.connect(clear)


## Spins the pickups.
func _process(delta: float) -> void:
	for node in _pickup_nodes:
		node.get_node("Gun").rotation.y += delta * SPIN
	for node in _health_nodes:
		node.rotation.y += delta * SPIN


## Drops everything, then draws `map` (a parsed net/map.gd), with every
## pickup hidden until the server says what's there.
func build(map, mode: String) -> void:
	clear()

	var b: Vector4 = map.bounds
	var plane := PlaneMesh.new()
	plane.size = Vector2(b.z - b.x, b.w - b.y)
	var floor_mesh := MeshInstance3D.new()
	floor_mesh.mesh = plane
	floor_mesh.position = Vector3((b.x + b.z) / 2, 0, (b.y + b.w) / 2)
	floor_mesh.material_override = Models.checker(Color(0.35, 0.37, 0.4), Color(0.5, 0.52, 0.55))
	add_child(floor_mesh)

	# Boxes and hulls merged into one mesh per CHUNK square (by centre), one
	# for the coloured ones and one for the checkered, so the map takes tens
	# of draw calls rather than one or two per box. Each one's colour goes on
	# its vertices.
	var box_mats := [Models.box_material(false), Models.box_material(true)]
	var chunks := {}
	_add_solids(chunks, map)
	if map.decor != null:
		_add_solids(chunks, map.decor)
	for key in chunks:
		var chunk := MeshInstance3D.new()
		chunk.mesh = chunks[key].commit()
		chunk.material_override = box_mats[int(key[0])]
		add_child(chunk)

	# Weapon spawners: a pad on the ground, with the weapon turning above it
	# once the server says what's there.
	var pad_mat := StandardMaterial3D.new()
	pad_mat.albedo_color = Color(0.2, 0.2, 0.22)
	for spawner in map.weapons:
		var node := Node3D.new()
		node.position = spawner.pos
		var pad := MeshInstance3D.new()
		var disc := CylinderMesh.new()
		disc.top_radius = 0.4
		disc.bottom_radius = 0.4
		disc.height = 0.04
		pad.mesh = disc
		pad.position.y = 0.02
		pad.material_override = pad_mat
		node.add_child(pad)
		var gun := Models.gun()
		gun.name = "Gun"
		gun.position.y = 0.8
		node.add_child(gun)
		var label := Label3D.new()
		label.name = "Label"
		label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
		label.position.y = 1.15
		label.font_size = 24
		# Up close it would fill the screen, and the pickup prompt names it.
		label.visibility_range_begin = 2.5
		label.visible = false
		node.add_child(label)
		add_child(node)
		_pickup_nodes.append(node)

	# Health packs: a red plus turning where each one sits, shown once the
	# server says it's there.
	for pos in map.health_packs:
		var node := Models.health_pack()
		node.position = pos
		node.visible = false
		add_child(node)
		_health_nodes.append(node)
	for pos in map.barrels:
		var node := Models.barrel()
		node.position = pos
		node.visible = false
		add_child(node)
		_barrel_nodes.append(node)
	# Lights: an omni light with a small glowing bulb where it is, so a lamp
	# reads as one at night. They cast no shadows, to keep a map of a hundred
	# of them cheap.
	var bulb_mesh := SphereMesh.new()
	bulb_mesh.radius = BULB_RADIUS
	bulb_mesh.height = BULB_RADIUS * 2
	bulb_mesh.radial_segments = 8
	bulb_mesh.rings = 4
	for light in map.lights:
		var colour: Color = LIGHT_COLOUR if light.colour.a == 0 else light.colour
		var omni := OmniLight3D.new()
		omni.position = light.pos
		omni.omni_range = light.range
		omni.omni_attenuation = 1.2
		omni.light_color = colour
		omni.light_energy = 1.5
		add_child(omni)
		var bulb := MeshInstance3D.new()
		bulb.mesh = bulb_mesh
		bulb.position = light.pos
		bulb.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		var mat := StandardMaterial3D.new()
		mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
		mat.albedo_color = colour
		bulb.material_override = mat
		add_child(bulb)
	var decor: int = 0 if map.decor == null else map.decor.box_min.size() + map.decor.obb_centre.size() + map.decor.hull_colour.size()
	print("map %s (%s): %d boxes, %d of them rotated, %d hulls, %d decorations, %d weapon spawners, %d health packs, %d barrels, %d vehicles" % [
		map.name, mode, map.box_min.size() + map.obb_centre.size(), map.obb_centre.size(), map.hull_colour.size(), decor,
		map.weapons.size(), map.health_packs.size(), map.barrels.size(), map.vehicles.size()])


## Adds every box and hull in `m` (a parsed net/map.gd) to `chunks`.
static func _add_solids(chunks: Dictionary, m) -> void:
	for i in m.box_min.size():
		var half: Vector3 = (m.box_max[i] - m.box_min[i]) / 2
		var centre: Vector3 = m.box_min[i] + half
		_add_box(_chunk(chunks, m.box_colour[i], centre), centre, half, Basis.IDENTITY, m.box_colour[i])
	for i in m.obb_centre.size():
		var axes: PackedVector3Array = m.obb_axes.slice(3 * i, 3 * i + 3)
		_add_box(_chunk(chunks, m.obb_colour[i], m.obb_centre[i]), m.obb_centre[i], m.obb_half[i],
			Basis(axes[0], axes[1], axes[2]), m.obb_colour[i])
	for i in m.hull_colour.size():
		var first: int = m.hull_vert_first[i]
		var last: int = m.hull_vert_first[i + 1]
		var centre := Vector3.ZERO
		for k in range(first, last):
			centre += m.hull_verts[k]
		centre /= last - first
		_add_hull(_chunk(chunks, m.hull_colour[i], centre), m, i, m.hull_colour[i])


## The SurfaceTool that takes a box of `colour` centred at `centre`: its
## CHUNK square's checkered one if `colour` is transparent (no colour of its
## own), or the coloured one. Starts it if it's the first.
static func _chunk(chunks: Dictionary, colour: Color, centre: Vector3) -> SurfaceTool:
	var key := [colour.a == 0, floori(centre.x / CHUNK), floori(centre.z / CHUNK)]
	if not chunks.has(key):
		var tool := SurfaceTool.new()
		tool.begin(Mesh.PRIMITIVE_TRIANGLES)
		chunks[key] = tool
	return chunks[key]


## Adds a box's 6 faces to `tool` in `colour`: centred at `centre`, `half`
## its size along each column of `axes` (unit length, right-handed).
static func _add_box(tool: SurfaceTool, centre: Vector3, half: Vector3, axes: Basis, colour: Color) -> void:
	tool.set_color(colour)
	for a in 3:
		var u := axes[a] * half[a]
		var v := axes[(a + 1) % 3] * half[(a + 1) % 3]
		var w := axes[(a + 2) % 3] * half[(a + 2) % 3]
		for side in [-1.0, 1.0]:
			var mid: Vector3 = centre + u * side
			# Clockwise seen from outside, which Godot draws as the front.
			var corners := [mid - v - w, mid + v - w, mid + v + w, mid - v + w]
			if side > 0:
				corners.reverse()
			tool.set_normal(axes[a] * side)
			for k in [0, 1, 2, 0, 2, 3]:
				tool.add_vertex(corners[k])


## Adds hull i of `map` to `tool` in `colour`: each face a fan of triangles
## with the face's own normal, for flat shading.
static func _add_hull(tool: SurfaceTool, map, i: int, colour: Color) -> void:
	tool.set_color(colour)
	for f in range(map.hull_face_first[i], map.hull_face_first[i + 1]):
		var first: int = map.hull_corner_first[f]
		var last: int = map.hull_corner_first[f + 1]
		tool.set_normal(map.hull_normal[f])
		var a: Vector3 = map.hull_verts[map.hull_corners[first]]
		# The map lists corners counter-clockwise seen from outside, and Godot
		# draws clockwise as the front.
		for k in range(first + 1, last - 1):
			tool.add_vertex(a)
			tool.add_vertex(map.hull_verts[map.hull_corners[k + 1]])
			tool.add_vertex(map.hull_verts[map.hull_corners[k]])


## Drops the map and everything on it.
func clear() -> void:
	# The old list would index a new map's spawners until the server says
	# what they hold.
	pickups = []
	_pickup_nodes.clear()
	_health_nodes.clear()
	_barrel_nodes.clear()
	for child in get_children():
		child.queue_free()


## Hides a barrel that blew up, until `pickups` says it's back.
func hide_barrel(i: int) -> void:
	if i < _barrel_nodes.size():
		_barrel_nodes[i].hide()


func _on_pickups(weapons: Array, health: Array, barrels: Array) -> void:
	pickups = weapons
	for i in mini(weapons.size(), _pickup_nodes.size()):
		var w: int = weapons[i]
		var node := _pickup_nodes[i]
		Models.show_gun(node.get_node("Gun"), w, true)
		var label: Label3D = node.get_node("Label")
		label.visible = w != P.WEAPON_NONE
		if label.visible:
			label.text = P.WEAPONS[w].name
	for i in mini(health.size(), _health_nodes.size()):
		_health_nodes[i].visible = health[i]
	for i in mini(barrels.size(), _barrel_nodes.size()):
		_barrel_nodes[i].visible = barrels[i]
