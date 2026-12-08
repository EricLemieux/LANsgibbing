extends "res://game/main.gd"
## Walks a map alone, with no server, to get a feel for its size: the game
## as it plays, but with nobody else in it. The vehicles are parked at their
## spawners and the pickups sit on theirs, but nothing can be picked up or
## driven, and shots go through everything but the map. You carry a rifle
## and a sniper, to try sight lines. Net.walk joins with no connection, and
## this script plays the server's part, sending a snapshot of where
## prediction has you after each input.
##
##   godot --path client --scene res://game/walk.tscn -- --map /abs/path/maps/NAME.map
##
## Without --map it walks WALK_MAP, which the Map tab's Walk button writes
## from the open scene, starting where WALK_START says (where the Map tab's
## view was looking) if you fit there. Otherwise you start at the first
## spawn. Disconnect in the Escape menu, or closing the window, ends it.

const GameMap := preload("res://net/map.gd")
const WALK_MAP := "user://walk.map"
## A ConfigFile: [walk] pos (Vector3), yaw (float).
const WALK_START := "user://walk.cfg"
const COLOUR := 0x3366cc

var _tick := 0
## The map's vehicles, parked, as snapshots list them.
var _parked: Array = []


func _ready() -> void:
    super()
    var args := OS.get_cmdline_user_args()
    var i := args.find("--map")
    var path := args[i + 1] if i >= 0 and i + 1 < args.size() else WALK_MAP
    var text := FileAccess.get_file_as_string(path)
    if text.is_empty():
        _fail("can't read %s" % path)
        return
    var map = GameMap.parse(text)
    if not map.error.is_empty():
        _fail("%s: %s" % [path, map.error])
        return
    if map.spawns.is_empty():
        _fail("%s has no spawns" % path)
        return
    var pos: Vector3 = map.spawns[0].pos
    var yaw: float = map.spawns[0].yaw
    var start := ConfigFile.new()
    if i < 0 and start.load(WALK_START) == OK:
        # A hair up, so standing on a block's top isn't in it.
        var at: Vector3 = start.get_value("walk", "pos", pos) + Vector3.UP * 0.01
        if map.player_fits(at):
            pos = at
            yaw = start.get_value("walk", "yaw", yaw)
    for v in map.vehicles:
        _parked.append({
            "id": _parked.size(), "kind": v.kind, "pos": v.pos + Vector3.UP * P.VEHICLES[v.kind].ride_height,
            "rot": Quaternion(Vector3.UP, v.yaw), "health": P.VEHICLES[v.kind].health, "colour": P.VEHICLE_COLOUR,
            "aim": Vector2.ZERO})

    Net.walk(map)
    Net.player_joined.emit(Net.player_id, "you", COLOUR)
    # Random spawners show a pistol.
    var weapons := []
    for spawner in map.weapons:
        weapons.append(P.WEAPON_PISTOL if spawner.weapon == P.WEAPON_NONE else spawner.weapon)
    var health := []
    health.resize(map.health_packs.size())
    health.fill(true)
    var barrels := []
    barrels.resize(map.barrels.size())
    barrels.fill(true)
    Net.pickups.emit(weapons, health, barrels)
    var me := Movement.State.new()
    me.pos = pos
    me.weapons.assign([P.WEAPON_RIFLE, P.WEAPON_SNIPER])
    _serve(me)
    _yaw = yaw
    _pitch = 0.0
    Net.disconnected.connect(get_tree().quit)


func _physics_process(delta: float) -> void:
    super(delta)
    if Net.offline and _has_snapshot:
        _serve(_prediction.state)


## Sends a snapshot of `me` as the server would, acking the newest input,
## so the game takes our predicted state as the truth.
func _serve(me: Movement.State) -> void:
    _tick += 1
    var e := {
        "player_id": Net.player_id, "pos": me.pos, "vel_y": me.vel_y, "yaw": _yaw, "pitch": _pitch,
        "health": P.MAX_HEALTH, "alive": true, "active_slot": me.active_slot, "sprinting": me.sprinting,
        "crouched": me.crouched, "frozen": false, "zoomed": me.zoomed, "weapons": me.weapons.duplicate(),
        "cooldowns": me.cooldowns.duplicate(), "spray": me.spray, "clip": me.clip.duplicate(),
        "spare": me.spare.duplicate(), "reload": me.reload, "grenades": me.grenades, "weapon": me.weapon(),
        "vehicle": -1, "seat": 0,
    }
    Net.snapshot_received.emit(_tick, Net.last_input_seq(), [e], _parked)


## Nothing can be picked up or got into.
func _interact_prompt() -> String:
    return ""


func _fail(message: String) -> void:
    printerr(message)
    OS.alert(message, "Can't walk the map")
    get_tree().quit(1)
