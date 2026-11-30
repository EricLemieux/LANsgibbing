@tool
extends EditorPlugin
## Adds the Map tab (map_editor.gd) to the editor's main screens.

const MapEditor := preload("res://addons/map_editor/map_editor.gd")

var _editor: MapEditor
## The edited scene's undo history. Its version changes on every commit,
## undo and redo, wherever they come from.
var _history: UndoRedo


func _enter_tree() -> void:
	_editor = MapEditor.new()
	_editor.undo = get_undo_redo()
	_editor.hide()
	EditorInterface.get_editor_main_screen().add_child(_editor)
	scene_changed.connect(_scene_changed)
	scene_saved.connect(_editor.scene_saved)
	EditorInterface.get_selection().selection_changed.connect(_editor.selection_changed)
	_watch_history(EditorInterface.get_edited_scene_root())


func _exit_tree() -> void:
	EditorInterface.get_selection().selection_changed.disconnect(_editor.selection_changed)
	_watch_history(null)
	_editor.queue_free()


func _has_main_screen() -> bool:
	return true


func _make_visible(visible: bool) -> void:
	_editor.visible = visible
	if visible:
		_editor.selection_changed()


func _get_plugin_name() -> String:
	return "Map"


func _get_plugin_icon() -> Texture2D:
	return EditorInterface.get_editor_theme().get_icon("CSGBox3D", "EditorIcons")


func _scene_changed(root: Node) -> void:
	_watch_history(root)
	_editor.scene_changed(root)


func _watch_history(root: Node) -> void:
	if _history != null and _history.version_changed.is_connected(_editor.history_changed):
		_history.version_changed.disconnect(_editor.history_changed)
	_history = null
	if root != null:
		var undo := get_undo_redo()
		_history = undo.get_history_undo_redo(undo.get_object_history_id(root))
		_history.version_changed.connect(_editor.history_changed)
