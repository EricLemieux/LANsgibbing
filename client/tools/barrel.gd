@tool
class_name Barrel
extends Marker3D
## An explosive barrel for map scenes. Add one from the Map tab's palette or
## with Add Node > Barrel, and put its origin where the barrel should stand,
## on the floor or a block's top. tools/map_export.gd writes it as a
## `barrel` line. The editor shows the red cylinder players see
## (client/game/models.gd builds it for the game).

const P := preload("res://net/protocol.gd")
const RED := Color(0.7, 0.08, 0.06)


func _ready() -> void:
    if not Engine.is_editor_hint():
        return
    var mesh := CylinderMesh.new()
    mesh.top_radius = P.BARREL_RADIUS
    mesh.bottom_radius = P.BARREL_RADIUS
    mesh.height = P.BARREL_HEIGHT
    var mat := StandardMaterial3D.new()
    mat.albedo_color = RED
    mesh.material = mat
    var body := MeshInstance3D.new()
    body.mesh = mesh
    body.position.y = P.BARREL_HEIGHT / 2
    # Internal and unowned, so it's never saved into the scene.
    add_child(body, false, INTERNAL_MODE_BACK)
