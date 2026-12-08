@tool
extends Control
## The Map tab's 3D view. It renders the edited map scene through a camera of
## its own, picks nodes under the mouse, and moves, turns and resizes them
## with a gizmo, through the editor's undo history. The selection is the
## editor's, so the Scene dock, the inspector and the 3D tab see the same
## nodes.
##
## Left click selects (Shift adds or removes) and dragging a node slides it
## along the floor. The middle button orbits (Shift pans), the wheel zooms,
## and holding the right button looks around while WASD, Q and E fly. In the
## top view both buttons pan. Ctrl while dragging flips snapping, and Alt
## while resizing moves both faces.

signal options_changed
## A drag moved, turned or resized something, or put it back.
signal transformed
signal duplicate_requested
signal delete_requested

const MapExport := preload("res://tools/map_export.gd")
const P := preload("res://net/protocol.gd")

enum Tool { SELECT, MOVE, ROTATE, SCALE }
## Handles are Vector3i(kind, axis, side): AXIS and PLANE (axis is the
## plane's normal) move, VIEW moves across the screen, BODY slides a node
## along the floor, RING turns and FACE (side ±1) resizes a block, wedge or
## pillar.
enum { NONE, AXIS, PLANE, VIEW, BODY, RING, FACE }
enum Nav { NONE, ORBIT, PAN }

## The grid and floor go on this render layer. The 3D tab's cameras draw
## layers 1-20 and the editor's own from 25 up, so they don't show.
const HELPER_LAYER := 1 << 22
const GRID_HALF := 100
const AXIS_COLOURS: Array[Color] = [Color(0.96, 0.2, 0.32), Color(0.53, 0.84, 0.01), Color(0.16, 0.55, 0.96)]
const HOT := Color(1, 0.9, 0.3)
const SELECTED := Color(1, 0.6, 0.1)
const HOVER := Color(1, 1, 1, 0.45)
const SPAWN_COLOUR := Color(0.35, 0.95, 0.45)
const WEAPON_COLOUR := Color(1, 0.85, 0.2)
const VEHICLE_COLOUR := Color(0.55, 0.8, 1)
const HEALTH_COLOUR := Color(1, 0.3, 0.3)
const BARREL_COLOUR := Color(1, 0.45, 0.2)
const POINT_COLOUR := Color(0.85, 0.85, 0.85)
## The player's collision box at a spawn, the space a weapon pad and its
## floating gun take (client/game/level.gd draws them), a health pack's
## box, which its plus turns inside, and the box around a barrel.
const PLAYER_BOX := AABB(Vector3(-P.PLAYER_HALF_WIDTH, 0, -P.PLAYER_HALF_WIDTH),
	Vector3(P.PLAYER_HALF_WIDTH * 2, P.PLAYER_HEIGHT, P.PLAYER_HALF_WIDTH * 2))
const PAD_BOX := AABB(Vector3(-0.4, 0, -0.4), Vector3(0.8, 1.0, 0.8))
const HEALTH_BOX := AABB(Vector3(-P.HEALTH_PACK_HALF_WIDTH, 0, -P.HEALTH_PACK_HALF_WIDTH),
	Vector3(P.HEALTH_PACK_HALF_WIDTH * 2, P.HEALTH_PACK_HEIGHT, P.HEALTH_PACK_HALF_WIDTH * 2))
const BARREL_BOX := AABB(Vector3(-P.BARREL_RADIUS, 0, -P.BARREL_RADIUS),
	Vector3(P.BARREL_RADIUS * 2, P.BARREL_HEIGHT, P.BARREL_RADIUS * 2))
const LIGHT_BOX := AABB(Vector3(-0.2, -0.2, -0.2), Vector3(0.4, 0.4, 0.4))
## A flag's pole and cloth, and the middle of a conquest point, where its
## label stands.
const FLAG_BOX := AABB(Vector3(-0.1, 0, -0.1), Vector3(0.95, 2.2, 0.2))
const POINT_BOX := AABB(Vector3(-0.5, 0, -0.5), Vector3(1.0, 3.0, 1.0))
## Gizmo length as a share of the view's height.
const GIZMO_SHARE := 0.12
## How near the mouse must be to a handle, in pixels.
const GRAB := 8.0
const MIN_SIZE := 0.01
const ACTION_NAMES := {AXIS: "Move", PLANE: "Move", VIEW: "Move", BODY: "Move", RING: "Rotate", FACE: "Resize block"}

var undo: EditorUndoRedoManager
var tool := Tool.MOVE:
	set(value):
		tool = value
		_changed()
var snap := true
## Metres; moves and resizes snap by this much.
var snap_step := 0.5
## Degrees.
var angle_step := 15.0
## Move and turn along the selected node's own axes instead of the world's.
var local_space := false:
	set(value):
		local_space = value
		_changed()
## Straight down, orthographic. Orbiting is off, and the other view comes
## back as it was.
var top_view := false:
	set(value):
		top_view = value
		_update_camera()

var _root: Node3D
var _viewport: SubViewport
var _camera: Camera3D
var _overlay: Control
var _grid_mesh: ArrayMesh
var _floor_mesh: PlaneMesh
var _grid := RID()
var _floor := RID()

## The scene's map nodes: {node: Node3D, kind: MapExport.Kind}.
var _items: Array[Dictionary] = []
var _focus := Vector3.ZERO
var _distance := 40.0
var _yaw := 0.0
var _pitch := -0.9
var _fly_speed := 10.0
## Camera for each scene path, so switching scenes keeps the view.
var _cameras := {}
var _nav := Nav.NONE
var _looking := false
var _look_from := Vector2.ZERO
var _hover: Node3D
var _hover_handle := Vector3i.ZERO
## A left press on a node that may become a BODY drag: {node, at, grab}.
var _press := {}
## The drag in progress, empty if none. See _begin_drag.
var _drag := {}
## What the drag has done so far, drawn by the mouse.
var _readout := ""


func _ready() -> void:
	focus_mode = FOCUS_ALL
	clip_contents = true
	var container := SubViewportContainer.new()
	container.stretch = true
	container.mouse_filter = MOUSE_FILTER_IGNORE
	container.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	add_child(container)
	_viewport = SubViewport.new()
	# The editor's own world, so this shows the scene being edited, lit by the
	# 3D tab's preview sun and sky when the scene has none.
	_viewport.world_3d = EditorInterface.get_editor_viewport_3d(0).find_world_3d()
	_viewport.msaa_3d = Viewport.MSAA_4X
	_viewport.gui_disable_input = true
	container.add_child(_viewport)
	_camera = Camera3D.new()
	_camera.near = 0.05
	_camera.far = 2000.0
	_camera.cull_mask = (1 << 20) - 1 | HELPER_LAYER
	_viewport.add_child(_camera)
	_overlay = Control.new()
	_overlay.mouse_filter = MOUSE_FILTER_IGNORE
	_overlay.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	_overlay.draw.connect(_draw_overlay)
	add_child(_overlay)

	var scenario := _viewport.world_3d.scenario
	_grid_mesh = _make_grid()
	_grid = RenderingServer.instance_create2(_grid_mesh.get_rid(), scenario)
	_floor_mesh = PlaneMesh.new()
	_floor_mesh.size = Vector2.ONE
	var floor_mat := StandardMaterial3D.new()
	floor_mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	floor_mat.albedo_color = Color(0.17, 0.18, 0.2)
	_floor_mesh.material = floor_mat
	_floor = RenderingServer.instance_create2(_floor_mesh.get_rid(), scenario)
	for rid in [_grid, _floor]:
		RenderingServer.instance_set_layer_mask(rid, HELPER_LAYER)
		RenderingServer.instance_geometry_set_cast_shadows_setting(rid, RenderingServer.SHADOW_CASTING_SETTING_OFF)
	set_process(false)
	_update_camera()


func _exit_tree() -> void:
	for rid in [_grid, _floor]:
		if rid.is_valid():
			RenderingServer.free_rid(rid)
	_grid = RID()
	_floor = RID()


func _notification(what: int) -> void:
	if what == NOTIFICATION_VISIBILITY_CHANGED and not is_visible_in_tree():
		_cancel_drag()
		_stop_look()
		_nav = Nav.NONE
	elif what == NOTIFICATION_RESIZED and _overlay != null:
		_overlay.queue_redraw()


## Shows `root`'s scene, or nothing if it's null. The camera comes back to
## where it was the last time this scene was shown, or frames the map.
func set_root(root: Node3D) -> void:
	if _root != null and is_instance_valid(_root) and not _root.scene_file_path.is_empty():
		_cameras[_root.scene_file_path] = [_focus, _distance, _yaw, _pitch, top_view]
	_root = root
	_cancel_drag()
	_hover = null
	_scan()
	if root != null and _cameras.has(root.scene_file_path):
		var c: Array = _cameras[root.scene_file_path]
		_focus = c[0]
		_distance = c[1]
		_yaw = c[2]
		_pitch = c[3]
		top_view = c[4]
	else:
		_yaw = 0.0
		_pitch = -0.9
		frame(true)
	options_changed.emit()


## Rescans the scene and redraws. The plugin calls this when the selection
## or undo history changes.
func refresh() -> void:
	_changed()


## Points the camera at the selection, or at the whole map if `all` or
## nothing's selected.
func frame(all := false) -> void:
	var nodes: Array = [] if all else _selected()
	if nodes.is_empty():
		nodes = [_root] if _has_root() else []
	var box := bounds(nodes)
	if box != AABB():
		# Far enough back that a ball around the box fits the view's height.
		_focus = box.get_center()
		_distance = clampf(box.size.length() / 2 / tan(deg_to_rad(_camera.fov) / 2) * 1.1, 3.0, 1000.0)
	_update_camera()


## The box round the solid parts of `nodes` and every map node under them,
## or AABB() if they have none.
func bounds(nodes: Array) -> AABB:
	var box := AABB()
	var any := false
	for node in nodes:
		for s in _shapes_under(node):
			var b: AABB = s[0] * s[1]
			box = b if not any else box.merge(b)
			any = true
	return box


## The size the Map tab resizes a node by: a CSGBox3D block's, a wedge's
## (PrismMesh), or a pillar's (CylinderMesh) as (diameter, height,
## diameter). Zero for anything else.
static func size_of(node: Node) -> Vector3:
	if node is CSGBox3D:
		return node.size
	if node is MeshInstance3D and node.mesh is PrismMesh:
		return node.mesh.size
	if node is MeshInstance3D and node.mesh is CylinderMesh:
		var d: float = node.mesh.bottom_radius * 2
		return Vector3(d, node.mesh.height, d)
	return Vector3.ZERO


## True if the node's X and Z sizes go together (a pillar is round).
static func round_size(node: Node) -> bool:
	return node is MeshInstance3D and node.mesh is CylinderMesh


## What to set to give a node from size_of size `v`: [property, value]. A
## mesh is copied, so nodes that shared it keep theirs.
static func resized(node: Node, v: Vector3) -> Array:
	v = v.max(Vector3.ONE * MIN_SIZE)
	if node is CSGBox3D:
		return ["size", v]
	var mesh: PrimitiveMesh = node.mesh.duplicate()
	if mesh is PrismMesh:
		mesh.size = v
	elif mesh is CylinderMesh:
		# A pillar that narrows keeps its taper.
		mesh.top_radius *= v.x / 2 / mesh.bottom_radius
		mesh.bottom_radius = v.x / 2
		mesh.height = v.y
	return ["mesh", mesh]


## Where a new node should go: the surface under the middle of the view (a
## block's top or the floor), snapped to the grid across X and Z.
func drop_point() -> Vector3:
	var o := _camera.project_ray_origin(size / 2)
	var d := _camera.project_ray_normal(size / 2)
	var best := INF
	for item in _items:
		if item.kind == MapExport.Kind.BOX or item.kind == MapExport.Kind.HULL:
			for s in _shapes(item.node, item.kind):
				best = minf(best, _ray_box(s[0], s[1], o, d))
	if d.y < -1e-4:
		best = minf(best, -o.y / d.y)
	var p := o + d * best if best < 1000.0 else Vector3(_focus.x, 0, _focus.z)
	if snap:
		p.x = snappedf(p.x, snap_step)
		p.z = snappedf(p.z, snap_step)
	return p


## The camera's heading to the nearest eighth of a turn, for new spawns and
## vehicles to face away from the camera.
func facing() -> float:
	return 0.0 if top_view else snappedf(_yaw, PI / 4)


# Input

func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		_mouse_button(event)
	elif event is InputEventMouseMotion:
		_mouse_motion(event)
	elif event is InputEventKey:
		if not _key(event):
			return
	elif event is InputEventPanGesture:
		if top_view:
			_focus += _pan_vector(-event.delta * 20)
		else:
			_orbit(event.delta * 20)
		_update_camera()
	elif event is InputEventMagnifyGesture:
		_zoom(1.0 / event.factor)
	else:
		return
	accept_event()


func _mouse_button(e: InputEventMouseButton) -> void:
	if e.pressed:
		grab_focus()
	match e.button_index:
		MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN:
			if not e.pressed:
				return
			var steps := e.factor if e.factor > 0 else 1.0
			var closer := e.button_index == MOUSE_BUTTON_WHEEL_UP
			if _looking:
				_fly_speed = clampf(_fly_speed * pow(1.25 if closer else 0.8, steps), 1.0, 200.0)
			else:
				_zoom(pow(0.85 if closer else 1 / 0.85, steps))
		MOUSE_BUTTON_MIDDLE:
			_nav = Nav.NONE
			if e.pressed:
				_nav = Nav.PAN if e.shift_pressed or top_view else Nav.ORBIT
		MOUSE_BUTTON_RIGHT:
			if e.pressed and not _drag.is_empty():
				_cancel_drag()
			elif e.pressed and top_view:
				_nav = Nav.PAN
			elif e.pressed:
				_looking = true
				_look_from = e.position
				Input.mouse_mode = Input.MOUSE_MODE_CAPTURED
				set_process(true)
			else:
				_nav = Nav.NONE
				_stop_look()
		MOUSE_BUTTON_LEFT:
			if e.pressed:
				_left_press(e)
			elif not _drag.is_empty():
				_end_drag()
			else:
				# A click on one of several selected nodes picks it alone.
				if not _press.is_empty() and _selected().size() > 1:
					_select(_press.node, false)
				_press = {}


func _mouse_motion(e: InputEventMouseMotion) -> void:
	if _looking:
		var eye := _camera.global_position
		_orbit(e.relative)
		_focus = eye - _view_basis().z * _distance
		_update_camera()
	elif _nav == Nav.ORBIT:
		_orbit(e.relative)
		_update_camera()
	elif _nav == Nav.PAN:
		_focus += _pan_vector(e.relative)
		_update_camera()
	elif not _drag.is_empty():
		_drag_to(e.position, e.ctrl_pressed)
	elif not _press.is_empty():
		if e.position.distance_to(_press.at) > 4 and tool <= Tool.MOVE:
			if _begin_drag(Vector3i(BODY, 0, 0), _press.at, _press.grab):
				_drag_to(e.position, e.ctrl_pressed)
			_press = {}
	else:
		var handle := _pick_handle(e.position)
		var hit := _pick(e.position) if handle == Vector3i.ZERO else {}
		var hover: Node3D = hit.get("node")
		if handle != _hover_handle or hover != _hover:
			_hover_handle = handle
			_hover = hover
			_overlay.queue_redraw()


func _key(e: InputEventKey) -> bool:
	if _looking:
		# WASD, Q and E fly; _process reads them.
		return true
	if not e.pressed or e.echo:
		return false
	if e.is_command_or_control_pressed():
		if e.keycode == KEY_D:
			duplicate_requested.emit()
			return true
		return false
	if e.alt_pressed:
		return false
	match e.keycode:
		KEY_Q:
			tool = Tool.SELECT
		KEY_W:
			tool = Tool.MOVE
		KEY_E:
			tool = Tool.ROTATE
		KEY_R:
			tool = Tool.SCALE
		KEY_T:
			local_space = not local_space
		KEY_Y:
			snap = not snap
		KEY_F:
			frame(e.shift_pressed)
		KEY_KP_7:
			top_view = not top_view
		KEY_DELETE:
			delete_requested.emit()
			return true
		KEY_ESCAPE:
			if not _drag.is_empty():
				_cancel_drag()
			else:
				EditorInterface.get_selection().clear()
			return true
		_:
			return false
	options_changed.emit()
	return true


func _left_press(e: InputEventMouseButton) -> void:
	if not _drag.is_empty() or not _has_root():
		return
	if tool != Tool.SELECT:
		var handle := _pick_handle(e.position)
		if handle != Vector3i.ZERO:
			_begin_drag(handle, e.position)
			return
	var hit := _pick(e.position)
	if e.shift_pressed:
		if not hit.is_empty():
			_select(hit.node, true)
		return
	if hit.is_empty():
		EditorInterface.get_selection().clear()
		return
	if hit.node not in _selected():
		_select(hit.node, false)
	_press = {"node": hit.node, "at": e.position, "grab": hit.point}


## Selects `node` alone, or adds or removes it if `toggle`.
func _select(node: Node3D, toggle: bool) -> void:
	var selection := EditorInterface.get_selection()
	if not toggle:
		selection.clear()
		selection.add_node(node)
	elif node in selection.get_selected_nodes():
		selection.remove_node(node)
	else:
		selection.add_node(node)


func _process(delta: float) -> void:
	if not _looking:
		set_process(false)
		return
	var b := _view_basis()
	var dir := Vector3.ZERO
	for pair in [[KEY_W, -b.z], [KEY_S, b.z], [KEY_A, -b.x], [KEY_D, b.x], [KEY_E, Vector3.UP], [KEY_Q, Vector3.DOWN]]:
		if Input.is_physical_key_pressed(pair[0]):
			dir += pair[1]
	if dir != Vector3.ZERO:
		var fast := 3.0 if Input.is_physical_key_pressed(KEY_SHIFT) else 1.0
		_focus += dir.normalized() * _fly_speed * fast * delta
		_update_camera()


func _stop_look() -> void:
	if not _looking:
		return
	_looking = false
	Input.mouse_mode = Input.MOUSE_MODE_VISIBLE
	warp_mouse(_look_from)


# Camera

func _view_basis() -> Basis:
	if top_view:
		return Basis.from_euler(Vector3(-PI / 2, 0, 0))
	return Basis.from_euler(Vector3(_pitch, _yaw, 0))


func _update_camera() -> void:
	if _camera == null:
		return
	var b := _view_basis()
	if top_view:
		_camera.projection = Camera3D.PROJECTION_ORTHOGONAL
		_camera.size = _view_height(_distance)
		_camera.transform = Transform3D(b, _focus + Vector3.UP * 500)
	else:
		_camera.projection = Camera3D.PROJECTION_PERSPECTIVE
		_camera.transform = Transform3D(b, _focus + b.z * _distance)
	if _overlay != null:
		_overlay.queue_redraw()


func _orbit(relative: Vector2) -> void:
	_yaw -= relative.x * 0.006
	_pitch = clampf(_pitch - relative.y * 0.006, -1.55, 1.55)


func _zoom(factor: float) -> void:
	_distance = clampf(_distance * factor, 0.5, 1000.0)
	_update_camera()


## How far the focus moves for the mouse moving `relative` pixels, so the
## point under the mouse stays under it.
func _pan_vector(relative: Vector2) -> Vector3:
	var b := _view_basis()
	var per_pixel := _view_height(_distance) / maxf(size.y, 1)
	return (-b.x * relative.x + b.y * relative.y) * per_pixel


## Metres the view spans from top to bottom, at `depth` in front of the
## camera.
func _view_height(depth: float) -> float:
	return 2.0 * maxf(depth, _camera.near) * tan(deg_to_rad(_camera.fov) / 2)


func _view_height_at(p: Vector3) -> float:
	if top_view:
		return _camera.size
	return _view_height((p - _camera.global_position).dot(-_camera.global_basis.z))


## Unit vector from `p` towards the camera.
func _to_camera(p: Vector3) -> Vector3:
	if top_view:
		return _camera.global_basis.z
	return (_camera.global_position - p).normalized()


# Scene

func _has_root() -> bool:
	return _root != null and is_instance_valid(_root) and _root.is_inside_tree()


func _changed() -> void:
	if _overlay == null:
		return
	_scan()
	_overlay.queue_redraw()


func _scan() -> void:
	_items.clear()
	if _has_root():
		_scan_node(_root)
	var bounds := AABB()
	var any := false
	for item in _items:
		if item.kind == MapExport.Kind.BOX or item.kind == MapExport.Kind.HULL:
			for s in _shapes(item.node, item.kind):
				var b: AABB = s[0] * s[1]
				bounds = b if not any else bounds.merge(b)
				any = true
	# The floor spans the play area the exporter writes: all boxes and hulls
	# on X and Z.
	if _floor.is_valid():
		RenderingServer.instance_set_visible(_floor, any)
		if any:
			var centre := bounds.get_center()
			var t := Transform3D(Basis.from_scale(Vector3(bounds.size.x, 1, bounds.size.z)), Vector3(centre.x, -0.005, centre.z))
			RenderingServer.instance_set_transform(_floor, t)


func _scan_node(node: Node) -> void:
	if node is Node3D and not node.visible:
		return
	var kind := MapExport.kind_of(node)
	if kind != MapExport.Kind.NONE:
		_items.append({"node": node, "kind": kind})
	for child in node.get_children():
		_scan_node(child)


## The selected nodes in this scene, last selected last.
func _selected() -> Array[Node3D]:
	var out: Array[Node3D] = []
	if not _has_root():
		return out
	for node in EditorInterface.get_selection().get_selected_nodes():
		if node is Node3D and node != _root and _root.is_ancestor_of(node):
			out.append(node)
	return out


## The node the gizmo sits on, or null.
func _primary() -> Node3D:
	var nodes := _selected()
	return nodes.back() if not nodes.is_empty() else null


## The selected nodes a drag moves: those with no selected ancestor.
func _transformable() -> Array[Node3D]:
	var out: Array[Node3D] = []
	if not _has_root():
		return out
	for node in EditorInterface.get_selection().get_transformable_selected_nodes():
		if node is Node3D and node != _root and _root.is_ancestor_of(node):
			out.append(node)
	return out


## The node's solid parts as [Transform3D, AABB] pairs: what's drawn when
## it's selected and what the mouse can pick.
func _shapes(node: Node3D, kind: int) -> Array:
	match kind:
		MapExport.Kind.BOX:
			var s := MapExport.box_size(node)
			return [[node.global_transform, AABB(-s / 2, s)]]
		MapExport.Kind.HULL:
			# Picked by the box round the mesh, which is close enough for the
			# shapes the palette makes.
			return [[node.global_transform, node.mesh.get_aabb()]]
		MapExport.Kind.SPAWN:
			return [[Transform3D(Basis(), node.global_position), PLAYER_BOX]]
		MapExport.Kind.WEAPON:
			return [[Transform3D(Basis(), node.global_position), PAD_BOX]]
		MapExport.Kind.HEALTH:
			return [[Transform3D(Basis(), node.global_position), HEALTH_BOX]]
		MapExport.Kind.BARREL:
			return [[Transform3D(Basis(), node.global_position), BARREL_BOX]]
		MapExport.Kind.LIGHT:
			return [[Transform3D(Basis(), node.global_position), LIGHT_BOX]]
		MapExport.Kind.FLAG:
			return [[Transform3D(Basis(), node.global_position), FLAG_BOX]]
		MapExport.Kind.POINT:
			return [[Transform3D(Basis(), node.global_position), POINT_BOX]]
		MapExport.Kind.VEHICLE:
			var out := []
			var stats: Dictionary = P.VEHICLES.get(node.kind, {})
			for b in stats.get("boxes", []):
				var half: Vector3 = b[1]
				var centre: Vector3 = b[0] + Vector3.UP * stats.ride_height
				out.append([node.global_transform, AABB(centre - half, half * 2)])
			return out
	return []


## Shapes of the node and every map node under it.
func _shapes_under(node: Node) -> Array:
	var out := []
	if node is Node3D:
		out.append_array(_shapes(node, MapExport.kind_of(node)))
	for child in node.get_children():
		if not (child is Node3D and not child.visible):
			out.append_array(_shapes_under(child))
	return out


## The node under the mouse and where the ray meets it: {node, point}, or
## empty. A node inside a blueprint copy picks the copy, which moves as one. Spawns, weapons, health packs, barrels, flags and points are drawn through walls,
## so they win over blocks and vehicles; otherwise the nearest wins, and a
## selected node wins a tie, so a duplicate on top of its original can be
## dragged off it.
func _pick(m: Vector2) -> Dictionary:
	var o := _camera.project_ray_origin(m)
	var d := _camera.project_ray_normal(m)
	var selected := _selected()
	var best := {}
	var best_t := INF
	var best_marker := false
	for item in _items:
		var marker: bool = item.kind in [MapExport.Kind.SPAWN, MapExport.Kind.WEAPON, MapExport.Kind.HEALTH, MapExport.Kind.BARREL,
			MapExport.Kind.FLAG, MapExport.Kind.POINT]
		if best_marker and not marker:
			continue
		for s in _shapes(item.node, item.kind):
			var t := _ray_box(s[0], s[1], o, d)
			if t == INF:
				continue
			if (marker and not best_marker) or t < best_t - 1e-4 or (t < best_t + 1e-4 and item.node in selected):
				best = {"node": item.node, "point": o + d * t}
				best_t = t
				best_marker = marker
	if not best.is_empty():
		best.node = _blueprint_of(best.node)
	return best


## The outermost blueprint copy (an instanced scene) that `node` is in, or
## `node` if it's in none.
func _blueprint_of(node: Node3D) -> Node3D:
	var out := node
	var n := node.get_parent()
	while n != null and n != _root:
		if not n.scene_file_path.is_empty():
			out = n
		n = n.get_parent()
	return out


## Distance along the ray to where it enters the box `aabb` placed by `t`,
## or INF if it misses or starts inside.
static func _ray_box(t: Transform3D, aabb: AABB, origin: Vector3, dir: Vector3) -> float:
	var inv := t.affine_inverse()
	var o := inv * origin
	var d := inv.basis * dir
	var near := -INF
	var far := INF
	for i in 3:
		if absf(d[i]) < 1e-9:
			if o[i] < aabb.position[i] or o[i] > aabb.end[i]:
				return INF
			continue
		var a := (aabb.position[i] - o[i]) / d[i]
		var b := (aabb.end[i] - o[i]) / d[i]
		near = maxf(near, minf(a, b))
		far = minf(far, maxf(a, b))
	return near if near <= far and near >= 0 else INF


# Gizmo

func _gizmo_axes(node: Node3D) -> Basis:
	return node.global_basis.orthonormalized() if local_space else Basis()


## Spawns, weapons, health packs, barrels, flags, points and vehicles only turn about Y, so only
## that ring shows unless a block or group is selected.
func _ring_axes() -> Array[int]:
	for node in _transformable():
		var kind := MapExport.kind_of(node)
		if kind == MapExport.Kind.BOX or kind == MapExport.Kind.HULL or kind == MapExport.Kind.NONE:
			return [0, 1, 2]
	return [1]


func _gizmo_shown() -> bool:
	return tool != Tool.SELECT and _primary() != null and not _transformable().is_empty()


## Where the handles are, in screen space, for drawing and picking:
## {handle: Vector3i, points: PackedVector2Array, depth: float}. An axis or
## ring is a polyline, a plane a quad, the VIEW handle and faces a point.
func _handles() -> Array[Dictionary]:
	var out: Array[Dictionary] = []
	if not _gizmo_shown():
		return out
	var primary := _primary()
	var p := primary.global_position
	if _camera.is_position_behind(p):
		return out
	var s := _view_height_at(p) * GIZMO_SHARE
	var axes := _gizmo_axes(primary)
	var to_cam := _to_camera(p)
	match tool:
		Tool.MOVE:
			out.append({"handle": Vector3i(VIEW, 0, 0), "points": PackedVector2Array([_screen(p)])})
			for k in 3:
				# A plane seen edge on, or an axis pointing at the camera,
				# can't be dragged sensibly, so it isn't shown.
				if absf(axes[k].dot(to_cam)) > 0.2:
					var u: Vector3 = axes[(k + 1) % 3] * s
					var v: Vector3 = axes[(k + 2) % 3] * s
					var quad := PackedVector2Array()
					for c in [Vector2(0.25, 0.25), Vector2(0.5, 0.25), Vector2(0.5, 0.5), Vector2(0.25, 0.5)]:
						quad.append(_screen(p + u * c.x + v * c.y))
					out.append({"handle": Vector3i(PLANE, k, 0), "points": quad})
			for i in 3:
				if absf(axes[i].dot(to_cam)) < 0.97:
					var line := PackedVector2Array([_screen(p), _screen(p + axes[i] * s)])
					out.append({"handle": Vector3i(AXIS, i, 0), "points": line})
		Tool.ROTATE:
			for k in _ring_axes():
				var ring := PackedVector2Array()
				for n in 49:
					ring.append(_screen(_ring_point(p, s, axes, k, TAU * n / 48)))
				out.append({"handle": Vector3i(RING, k, 0), "points": ring})
		Tool.SCALE:
			var box_size := size_of(primary)
			if box_size != Vector3.ZERO:
				var t := primary.global_transform
				for i in 3:
					for side in [-1, 1]:
						var local := Vector3.ZERO
						local[i] = side * box_size[i] / 2
						var w := t * local
						if not _camera.is_position_behind(w):
							var depth := (w - _camera.global_position).dot(-_camera.global_basis.z)
							out.append({"handle": Vector3i(FACE, i, side), "points": PackedVector2Array([_screen(w)]), "depth": depth})
	return out


func _ring_point(p: Vector3, s: float, axes: Basis, k: int, angle: float) -> Vector3:
	return p + (axes[(k + 1) % 3] * cos(angle) + axes[(k + 2) % 3] * sin(angle)) * s


func _pick_handle(m: Vector2) -> Vector3i:
	var best := Vector3i.ZERO
	var best_d := GRAB
	var best_depth := INF
	for h in _handles():
		var pts: PackedVector2Array = h.points
		var handle: Vector3i = h.handle
		var d := INF
		match handle.x:
			VIEW:
				if m.distance_to(pts[0]) < GRAB:
					return handle
			PLANE:
				if Geometry2D.is_point_in_polygon(m, pts):
					return handle
			FACE:
				d = m.distance_to(pts[0])
				# Two faces can line up on screen; take the nearer one.
				if d < GRAB and h.depth < best_depth:
					best = handle
					best_depth = h.depth
				continue
			_:
				for i in pts.size() - 1:
					d = minf(d, m.distance_to(Geometry2D.get_closest_point_to_segment(m, pts[i], pts[i + 1])))
		if d < best_d:
			best = handle
			best_d = d
	return best


## Starts dragging `handle` from the mouse at `m`. `grab` is where a BODY
## drag took hold of its node. Returns false if the handle can't be dragged
## from this angle.
func _begin_drag(handle: Vector3i, m: Vector2, grab := Vector3.ZERO) -> bool:
	var nodes := _transformable()
	var primary := _primary()
	if nodes.is_empty() or primary == null:
		return false
	if handle.x == FACE:
		nodes = [primary]
	var p := primary.global_position
	var axes := _gizmo_axes(primary)
	var drag := {
		"handle": handle, "press": m, "nodes": nodes, "pivot": p, "axes": axes, "moved": false,
		"starts": nodes.map(func(n: Node3D) -> Transform3D: return n.global_transform),
		"locals": nodes.map(func(n: Node3D) -> Transform3D: return n.transform),
	}
	match handle.x:
		AXIS:
			drag.t0 = _line_param(p, axes[handle.y], m)
		PLANE, VIEW, BODY:
			var normal: Vector3 = axes[handle.y] if handle.x == PLANE else _to_camera(p) if handle.x == VIEW else Vector3.UP
			drag.plane = Plane(normal, grab if handle.x == BODY else p)
			drag.hit0 = _plane_hit(drag.plane, m)
			if drag.hit0 == null:
				return false
		RING:
			# Turning follows the mouse along the ring's direction on screen
			# where it was grabbed: `tangent` is pixels per radian there.
			var s := _view_height_at(p) * GIZMO_SHARE
			var angle := 0.0
			var nearest := INF
			for n in 48:
				var a := TAU * n / 48
				var dist := m.distance_to(_screen(_ring_point(p, s, axes, handle.y, a)))
				if dist < nearest:
					nearest = dist
					angle = a
			var ahead := _screen(_ring_point(p, s, axes, handle.y, angle + 0.01))
			var behind := _screen(_ring_point(p, s, axes, handle.y, angle - 0.01))
			drag.tangent = (ahead - behind) / 0.02
		FACE:
			var t := primary.global_transform
			var local := Vector3.ZERO
			drag.size0 = size_of(primary)
			local[handle.y] = handle.z * drag.size0[handle.y] / 2
			# Only the block under the gizmo resizes. What resizing sets:
			# its size, or its mesh, and what that was.
			drag.box = primary
			drag.property = resized(primary, drag.size0)[0]
			drag.value0 = primary.get(drag.property)
			drag.face = t * local
			drag.normal = t.basis[handle.y].normalized() * handle.z
			drag.scale = t.basis[handle.y].length()
			drag.t0 = _line_param(drag.face, drag.normal, m)
	_drag = drag
	_press = {}
	return true


func _drag_to(m: Vector2, flip_snap: bool) -> void:
	var d := _drag
	var snapping := snap != flip_snap
	var handle: Vector3i = d.handle
	if m.distance_to(d.press) > 2:
		d.moved = true
	match handle.x:
		AXIS:
			var axis: Vector3 = d.axes[handle.y]
			var t := _line_param(d.pivot, axis, m)
			if is_nan(t):
				return
			var along := _snap(t - d.t0, snap_step, snapping)
			_move(axis * along)
			_readout = "%+.2f m" % along
		PLANE, VIEW, BODY:
			var hit = _plane_hit(d.plane, m)
			if hit == null:
				return
			var delta: Vector3 = hit - d.hit0
			if handle.x == PLANE:
				var u: Vector3 = d.axes[(handle.y + 1) % 3]
				var v: Vector3 = d.axes[(handle.y + 2) % 3]
				delta = u * _snap(delta.dot(u), snap_step, snapping) + v * _snap(delta.dot(v), snap_step, snapping)
			else:
				if handle.x == BODY:
					delta.y = 0
				for i in 3:
					delta[i] = _snap(delta[i], snap_step, snapping)
			_move(delta)
			_readout = "%+.2f, %+.2f, %+.2f m" % [delta.x, delta.y, delta.z]
		RING:
			var tangent: Vector2 = d.tangent
			var speed := maxf(tangent.length(), 40.0)
			var direction := tangent.normalized() if tangent.length() > 1e-3 else Vector2.RIGHT
			var angle := _snap((m - d.press).dot(direction) / speed, deg_to_rad(angle_step), snapping)
			_turn(d.axes[handle.y], angle)
			_readout = "%+.1f°" % rad_to_deg(angle)
		FACE:
			var t := _line_param(d.face, d.normal, m)
			if is_nan(t):
				return
			var both := Input.is_key_pressed(KEY_ALT)
			var i := handle.y
			var size0: Vector3 = d.size0
			var grow: float = _snap(t - d.t0, snap_step, snapping) / d.scale * (2.0 if both else 1.0)
			var new_size := size0
			new_size[i] = maxf(size0[i] + grow, MIN_SIZE)
			var box: Node3D = d.box
			if round_size(box) and i != 1:
				new_size[2 - i] = new_size[i]
			box.set(d.property, resized(box, new_size)[1])
			var start: Transform3D = d.starts[0]
			var shift: float = 0.0 if both else (new_size[i] - size0[i]) * d.scale / 2
			box.global_transform = Transform3D(start.basis, start.origin + d.normal * shift)
			_readout = "%.2f m" % (new_size[i] * d.scale)
	_changed()
	transformed.emit()


func _move(delta: Vector3) -> void:
	for i in _drag.nodes.size():
		var start: Transform3D = _drag.starts[i]
		_drag.nodes[i].global_transform = Transform3D(start.basis, start.origin + delta)


## Turns the dragged nodes by `angle` about `axis` through the pivot.
func _turn(axis: Vector3, angle: float) -> void:
	var p: Vector3 = _drag.pivot
	var r := Basis(axis, angle)
	var about := Transform3D(r, p - r * p)
	for i in _drag.nodes.size():
		_drag.nodes[i].global_transform = about * _drag.starts[i]


func _end_drag() -> void:
	var d := _drag
	_drag = {}
	_readout = ""
	if not d.moved:
		_changed()
		return
	var handle: Vector3i = d.handle
	undo.create_action(ACTION_NAMES[handle.x])
	for i in d.nodes.size():
		var node: Node3D = d.nodes[i]
		undo.add_do_property(node, "transform", node.transform)
		undo.add_undo_property(node, "transform", d.locals[i])
	if handle.x == FACE:
		undo.add_do_property(d.box, d.property, d.box.get(d.property))
		undo.add_undo_property(d.box, d.property, d.value0)
	undo.commit_action(false)
	_changed()


func _cancel_drag() -> void:
	if _drag.is_empty():
		_press = {}
		return
	for i in _drag.nodes.size():
		if is_instance_valid(_drag.nodes[i]):
			_drag.nodes[i].transform = _drag.locals[i]
	if _drag.handle.x == FACE and is_instance_valid(_drag.box):
		_drag.box.set(_drag.property, _drag.value0)
	_drag = {}
	_readout = ""
	_changed()
	transformed.emit()


## Where along the line `o + t * dir` (dir a unit vector) comes closest to
## the mouse ray, or NAN if they're parallel.
func _line_param(o: Vector3, dir: Vector3, m: Vector2) -> float:
	var ro := _camera.project_ray_origin(m)
	var rd := _camera.project_ray_normal(m)
	var w := o - ro
	var b := dir.dot(rd)
	var denom := 1.0 - b * b
	if denom < 1e-6:
		return NAN
	return (b * rd.dot(w) - dir.dot(w)) / denom


func _plane_hit(plane: Plane, m: Vector2) -> Variant:
	return plane.intersects_ray(_camera.project_ray_origin(m), _camera.project_ray_normal(m))


static func _snap(value: float, step: float, snapping: bool) -> float:
	return snappedf(value, step) if snapping and step > 0 else value


# Drawing

func _screen(p: Vector3) -> Vector2:
	return _camera.unproject_position(p)


## Draws a line between two points in the world, cut where it passes behind
## the camera.
func _line(a: Vector3, b: Vector3, colour: Color, width := 1.0) -> void:
	var eye := _camera.global_position
	var forward := -_camera.global_basis.z
	var da := (a - eye).dot(forward) - _camera.near * 2
	var db := (b - eye).dot(forward) - _camera.near * 2
	if da < 0 and db < 0:
		return
	if da < 0:
		a = a.lerp(b, da / (da - db))
	elif db < 0:
		b = b.lerp(a, db / (db - da))
	_overlay.draw_line(_screen(a), _screen(b), colour, width, true)


func _wire(t: Transform3D, box: AABB, colour: Color, width := 1.0) -> void:
	var corners: Array[Vector3] = []
	for i in 8:
		corners.append(t * (box.position + box.size * Vector3(i & 1, (i >> 1) & 1, (i >> 2) & 1)))
	for i in 8:
		for bit in [1, 2, 4]:
			if i & bit == 0:
				_line(corners[i], corners[i | bit], colour, width)


## An arrow along the floor from `from` towards `dir` (its length is the
## arrow's).
func _arrow(from: Vector3, dir: Vector3, colour: Color) -> void:
	var tip := from + dir
	var side := dir.cross(Vector3.UP) * 0.3
	_line(from, tip, colour, 2)
	_line(tip, tip - dir * 0.35 + side, colour, 2)
	_line(tip, tip - dir * 0.35 - side, colour, 2)


## A level circle round `centre`, `radius` across.
func _circle(centre: Vector3, radius: float, colour: Color) -> void:
	for n in 48:
		var a := TAU * n / 48
		var b := TAU * (n + 1) / 48
		_line(centre + Vector3(cos(a), 0, sin(a)) * radius, centre + Vector3(cos(b), 0, sin(b)) * radius, colour)


func _draw_overlay() -> void:
	if not _has_root():
		return
	for item in _items:
		var node: Node3D = item.node
		var p := node.global_position
		match item.kind:
			MapExport.Kind.SPAWN:
				_wire(Transform3D(Basis(), p), PLAYER_BOX, SPAWN_COLOUR)
				_arrow(p, _flat_forward(node) * 1.2, SPAWN_COLOUR)
			MapExport.Kind.WEAPON:
				for n in 24:
					var a := TAU * n / 24
					var b := TAU * (n + 1) / 24
					_line(p + Vector3(cos(a), 0, sin(a)) * 0.4, p + Vector3(cos(b), 0, sin(b)) * 0.4, WEAPON_COLOUR)
				_line(p, p + Vector3.UP * 0.8, WEAPON_COLOUR)
			MapExport.Kind.HEALTH:
				# A plus on the floor, as wide as the pack.
				var a := P.HEALTH_PACK_HALF_WIDTH
				var t := a / 3
				var corners: Array[Vector2] = [Vector2(-t, -a), Vector2(t, -a), Vector2(t, -t), Vector2(a, -t), Vector2(a, t),
					Vector2(t, t), Vector2(t, a), Vector2(-t, a), Vector2(-t, t), Vector2(-a, t), Vector2(-a, -t), Vector2(-t, -t)]
				for n in corners.size():
					var c := corners[n]
					var d := corners[(n + 1) % corners.size()]
					_line(p + Vector3(c.x, 0, c.y), p + Vector3(d.x, 0, d.y), HEALTH_COLOUR)
			MapExport.Kind.BARREL:
				# Its bottom and top rims.
				for y in [0.0, P.BARREL_HEIGHT]:
					for n in 16:
						var a := TAU * n / 16
						var b := TAU * (n + 1) / 16
						var r := P.BARREL_RADIUS
						_line(p + Vector3(cos(a) * r, y, sin(a) * r), p + Vector3(cos(b) * r, y, sin(b) * r), BARREL_COLOUR)
			MapExport.Kind.VEHICLE:
				_arrow(p, _flat_forward(node) * 3.0, VEHICLE_COLOUR)
			MapExport.Kind.FLAG:
				# The pole and the circle a player touches it from.
				var colour := Color.hex(P.TEAMS[node.team].colour << 8 | 0xff) if node.team < P.TEAMS.size() else Color.WHITE
				_line(p, p + Vector3.UP * 2.2, colour, 2)
				_circle(p, P.FLAG_RADIUS, colour)
			MapExport.Kind.POINT:
				_circle(p, P.POINT_RADIUS, POINT_COLOUR)
				_line(p, p + Vector3.UP * 3.0, POINT_COLOUR)
	var selected := _selected()
	if _hover != null and is_instance_valid(_hover) and _hover.is_inside_tree() and _hover not in selected and _drag.is_empty():
		for s in _shapes_under(_hover):
			_wire(s[0], s[1], HOVER)
	for node in selected:
		for s in _shapes_under(node):
			_wire(s[0], s[1], SELECTED, 2)
	_draw_gizmo()
	if not _readout.is_empty():
		var font := get_theme_default_font()
		var font_size := get_theme_default_font_size()
		var at := get_local_mouse_position() + Vector2(18, -10)
		var box := Rect2(at - Vector2(4, font_size), font.get_string_size(_readout, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size) + Vector2(8, 6))
		_overlay.draw_rect(box, Color(0, 0, 0, 0.6))
		_overlay.draw_string(font, at, _readout, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size)


func _flat_forward(node: Node3D) -> Vector3:
	var f := -node.global_basis.z
	f.y = 0
	return f.normalized() if f.length() > 1e-4 else Vector3.FORWARD


func _draw_gizmo() -> void:
	var active: Vector3i = _drag.handle if not _drag.is_empty() else _hover_handle
	for h in _handles():
		var handle: Vector3i = h.handle
		var pts: PackedVector2Array = h.points
		var colour := HOT if handle == active else AXIS_COLOURS[handle.y]
		match handle.x:
			VIEW:
				_overlay.draw_arc(pts[0], 6, 0, TAU, 24, HOT if handle == active else Color.WHITE, 2, true)
			PLANE:
				colour.a = 0.8 if handle == active else 0.45
				_overlay.draw_colored_polygon(pts, colour)
			AXIS:
				_overlay.draw_line(pts[0], pts[1], colour, 2.5, true)
				var dir := (pts[1] - pts[0]).normalized()
				var side := dir.orthogonal() * 5
				_overlay.draw_colored_polygon(PackedVector2Array([pts[1] + dir * 12, pts[1] + side, pts[1] - side]), colour)
			RING:
				_draw_ring(handle.y, pts, colour)
			FACE:
				_overlay.draw_rect(Rect2(pts[0] - Vector2(5, 5), Vector2(10, 10)), colour)
				_overlay.draw_rect(Rect2(pts[0] - Vector2(5, 5), Vector2(10, 10)), Color.BLACK, false, 1)


## The half of a ring facing the camera is drawn solid, the far half faint.
func _draw_ring(k: int, pts: PackedVector2Array, colour: Color) -> void:
	var primary := _primary()
	var p := primary.global_position
	var axes := _gizmo_axes(primary)
	var to_cam := _to_camera(p)
	var faint := Color(colour, 0.25)
	for n in pts.size() - 1:
		var mid := (axes[(k + 1) % 3] * cos(TAU * (n + 0.5) / 48) + axes[(k + 2) % 3] * sin(TAU * (n + 0.5) / 48))
		var front := mid.dot(to_cam) >= -0.05
		_overlay.draw_line(pts[n], pts[n + 1], colour if front else faint, 2.5 if front else 1.5, true)


func _make_grid() -> ArrayMesh:
	var verts := PackedVector3Array()
	var colours := PackedColorArray()
	for i in range(-GRID_HALF, GRID_HALF + 1):
		var c := Color(1, 1, 1, 0.22 if i % 5 == 0 else 0.07)
		# The lines through the origin are the X (red) and Z (blue) axes.
		verts.append_array([Vector3(i, 0, -GRID_HALF), Vector3(i, 0, GRID_HALF)])
		var along_z := Color(AXIS_COLOURS[2], 0.6) if i == 0 else c
		colours.append_array([along_z, along_z])
		verts.append_array([Vector3(-GRID_HALF, 0, i), Vector3(GRID_HALF, 0, i)])
		var along_x := Color(AXIS_COLOURS[0], 0.6) if i == 0 else c
		colours.append_array([along_x, along_x])
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = verts
	arrays[Mesh.ARRAY_COLOR] = colours
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_LINES, arrays)
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.vertex_color_use_as_albedo = true
	mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	mesh.surface_set_material(0, mat)
	return mesh
