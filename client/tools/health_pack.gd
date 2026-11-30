@tool
class_name HealthPack
extends Marker3D
## A health pack for map scenes. Add one from the Map tab's palette or with
## Add Node > HealthPack, and put its origin where the pack should sit, on
## the floor or a block's top. tools/map_export.gd writes it as a `health`
## line. The editor shows the red plus players see (client/game/models.gd
## builds it for the game).

const P := preload("res://net/protocol.gd")
const RED := Color(0.9, 0.05, 0.05)
const DEPTH := 0.12


func _ready() -> void:
	if not Engine.is_editor_hint():
		return
	var mat := StandardMaterial3D.new()
	mat.albedo_color = RED
	var arm := P.HEALTH_PACK_HALF_WIDTH * 2
	for size in [Vector3(arm, arm / 3, DEPTH), Vector3(arm / 3, arm, DEPTH)]:
		var mesh := BoxMesh.new()
		mesh.size = size
		var bar := MeshInstance3D.new()
		bar.mesh = mesh
		bar.material_override = mat
		bar.position.y = P.HEALTH_PACK_HEIGHT - arm / 2
		# Internal and unowned, so it's never saved into the scene.
		add_child(bar, false, INTERNAL_MODE_BACK)
