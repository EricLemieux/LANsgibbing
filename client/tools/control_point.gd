@tool
class_name ControlPoint
extends Marker3D
## A conquest point for map scenes. Add one from the Map tab's palette or
## with Add Node > ControlPoint, and put its origin on the ground in the
## middle of the spot to fight over. Points are named A, B, C and so on in
## the order they appear in the scene tree; a map has at most 8, and
## conquest needs at least one. tools/map_export.gd writes it as a `point`
## line; other modes leave it out. The editor shows the circle players
## have to stand in (client/game/objectives.gd draws it for the game).

const P := preload("res://net/protocol.gd")
const COLOUR := Color(0.75, 0.75, 0.75, 0.35)


func _ready() -> void:
	if not Engine.is_editor_hint():
		return
	var mesh := CylinderMesh.new()
	mesh.top_radius = P.POINT_RADIUS
	mesh.bottom_radius = P.POINT_RADIUS
	mesh.height = 0.05
	mesh.radial_segments = 48
	var mat := StandardMaterial3D.new()
	mat.albedo_color = COLOUR
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mesh.material = mat
	var disc := MeshInstance3D.new()
	disc.mesh = mesh
	disc.position.y = 0.03
	# Internal and unowned, so it's never saved into the scene.
	add_child(disc, false, INTERNAL_MODE_BACK)
	var label := Label3D.new()
	label.billboard = BaseMaterial3D.BILLBOARD_ENABLED
	label.position.y = 3.0
	label.text = "point"
	label.font_size = 64
	add_child(label, false, INTERNAL_MODE_BACK)
