extends Node3D
## Grenades on their way. They bounce, so unlike rockets they can't be drawn
## from where they left: every snapshot says where each one is, and each is
## drawn at the render tick other players are, between the two snapshots
## around it. GrenadeExploded blows one up. Grenades are under this node,
## which sits at the origin, and go when the map changes or the connection
## drops.

const Effects := preload("res://game/effects.gd")
const Models := preload("res://game/models.gd")
## Snapshots kept, a few more than the render tick is ever behind.
const MAX_SNAPSHOTS := 8
## How big a grenade's blast looks, next to a rocket's.
const BLAST_SIZE := 0.8
## A grenade tumbles this fast while it moves (radians per metre).
const TUMBLE := 6.0

## Where blasts go off.
var effects: Effects
var _snaps: Array[Dictionary] = []  # {tick, grenades: {id: pos}}, oldest first
var _nodes := {}  # id -> Node3D
## Grenades that blew up, kept out of older snapshots still being drawn.
var _gone := {}  # id -> true


func _ready() -> void:
	Net.grenades.connect(_on_grenades)
	Net.grenade_exploded.connect(_on_grenade_exploded)
	Net.map_loaded.connect(func(_map, _mode: String) -> void: clear())
	Net.disconnected.connect(clear)


## Puts each grenade where it was at `render_tick`, the tick other players
## are drawn at.
func update(render_tick: float) -> void:
	var before := {}
	var after := {}
	for snap in _snaps:
		if snap.tick <= render_tick:
			before = snap
		else:
			after = snap
			break
	var shown: Dictionary = before.grenades if not before.is_empty() else {}
	for id in shown:
		if _gone.has(id):
			continue
		var pos: Vector3 = shown[id]
		if not after.is_empty() and after.grenades.has(id):
			pos = pos.lerp(after.grenades[id], (render_tick - before.tick) / float(after.tick - before.tick))
		var node: Node3D = _nodes.get(id)
		if node == null:
			node = Models.grenade()
			node.position = pos
			add_child(node)
			_nodes[id] = node
		node.rotate_x(node.position.distance_to(pos) * TUMBLE)
		node.position = pos
	for id in _nodes.keys():
		if not shown.has(id) or _gone.has(id):
			_nodes[id].queue_free()
			_nodes.erase(id)


## Drops every grenade without blowing anything up.
func clear() -> void:
	_snaps.clear()
	_gone.clear()
	for id in _nodes:
		_nodes[id].queue_free()
	_nodes.clear()


func _on_grenades(tick: int, list: Array) -> void:
	if not _snaps.is_empty() and tick <= _snaps[-1].tick:
		return
	var by_id := {}
	for g in list:
		by_id[g.id] = g.pos
	_snaps.append({"tick": tick, "grenades": by_id})
	if _snaps.size() > MAX_SNAPSHOTS:
		_snaps.pop_front()
	# IDs wrap, so forget blown-up ones once no snapshot has them.
	for id in _gone.keys():
		if not _snaps.any(func(s: Dictionary) -> bool: return s.grenades.has(id)):
			_gone.erase(id)


func _on_grenade_exploded(id: int, pos: Vector3, _hit: bool) -> void:
	_gone[id] = true
	effects.explode(pos, BLAST_SIZE)
