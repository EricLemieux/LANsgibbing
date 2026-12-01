extends Node3D
## The map as drawn: floor, boxes, weapon spawner pads with the weapon each
## holds turning above it, health packs and barrels. build() replaces it all
## for a new map. main.gd puts vehicle models here too, so they go with the map.

const P := preload("res://net/protocol.gd")
const Models := preload("res://game/models.gd")
## How fast pickups turn, in radians per second.
const SPIN := 1.5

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

	# One material per colour, so boxes of a colour share it.
	var box_mats := {}
	for c in Array(map.box_colour) + Array(map.obb_colour):
		if not box_mats.has(c):
			box_mats[c] = Models.box_material(c)
	for i in map.box_min.size():
		var size: Vector3 = map.box_max[i] - map.box_min[i]
		add_child(Models.box(map.box_min[i] + size / 2, size, box_mats[map.box_colour[i]]))
	for i in map.obb_centre.size():
		var mesh := BoxMesh.new()
		mesh.size = map.obb_half[i] * 2
		var box := MeshInstance3D.new()
		box.mesh = mesh
		var axes: PackedVector3Array = map.obb_axes.slice(3 * i, 3 * i + 3)
		box.transform = Transform3D(Basis(axes[0], axes[1], axes[2]), map.obb_centre[i])
		box.material_override = box_mats[map.obb_colour[i]]
		add_child(box)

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
	print("map %s (%s): %d boxes, %d of them rotated, %d weapon spawners, %d health packs, %d barrels, %d vehicles" % [
		map.name, mode, map.box_count(), map.obb_centre.size(), map.weapons.size(), map.health_packs.size(),
		map.barrels.size(), map.vehicles.size()])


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
