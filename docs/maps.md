# Making maps

Maps start as Godot scenes in `client/maps_src/`. Saving one writes the map
file the server loads, `maps/NAME.map`, a text format described in
[PROTOCOL.md](../protocol/PROTOCOL.md). `just export-map NAME` does the same
from the command line.

## The Map tab

Open the client in the editor (`godot -e --path client`) and pick the Map tab
at the top, beside 2D, 3D and Script. With no map scene open, the tab lists
the ones in `client/maps_src/` and starts new ones: a 30 m walled square with
a spawn at each end, which plays as it is. With a map scene open, it has three
parts.

On the left, a palette adds pieces on whatever surface is in the middle of the
view: blocks, ramps, wedges, pillars and rocks, spawns, health packs, barrels,
a flag base for each team and conquest points, a spawner for each weapon (or a
random one) and vehicle spawners. Spawns,
vehicles and ramps face away from the camera.

In the middle, a 3D view. Click selects, Shift+click adds to the selection,
and dragging a node slides it along the floor. Q, W, E and R pick select,
move, rotate and resize. Resize drags a block's faces, and Alt moves both
faces at once. Moves snap to 0.5 m and turns to 15°. Y turns snapping off, and
Ctrl flips it during a drag. The middle button orbits, Shift+middle pans, the
wheel zooms, and holding the right button flies with WASD. F frames the
selection, and Top looks straight down.

On the right, the numbers the map file keeps for the selected node: its
position, a block's size and yaw, pitch and roll, a spawn's facing and team,
or a spawner's weapon or vehicle. The Decoration checkbox makes a node, and
everything under it, something players see but nothing collides with.

Spawns show as a player-sized box with an arrow the way players face, weapon
spawners as their pad, health packs as the red plus players see, barrels as
their red cylinder, flag bases as the flag in their team's colour, conquest
points as the circle players capture from, and vehicle spawners as the
vehicle's outline. The dark
floor is the play area the map gets, which is the X and Z extent of all the
blocks.

Saving the scene writes the map file, unless Export on save is unticked. Walk
drops you into the open scene on foot, saved or not, with no server, to get a
feel for its size; `just walk NAME` does the same for a saved map. Undo, the
Scene dock and the inspector all work as usual. For anything else, like
renaming or regrouping nodes, the 3D tab edits the same scene with the same
selection.

## Blueprints

Blueprints are pieces for reuse across maps, like a building or a stack of
crates. Select the blocks, type a name under Blueprints in the palette and
click Save selection. That writes `client/maps_src/blueprints/NAME.tscn` and
puts a copy of it where the blocks were. Every blueprint is listed in the
palette, and clicking one adds a copy. A copy moves and turns as one piece.

To change every copy at once, open the blueprint with the pencil beside it (or
Open blueprint on a selected copy), edit it like a map and save it. Saving
re-exports every map that uses it. Unlink turns one copy back into plain
blocks that belong to that map.

## What goes in a map

| In the scene | In the map file | Notes |
|---|---|---|
| `CSGBox3D` or `BoxMesh` | `box` | Axis-aligned boxes are cheapest; rotated ones cost more |
| Any other convex mesh | `hull` | At most 32 faces and 64 vertices. A concave mesh fails the export with its name |
| `SpawnPoint`, or a `Marker3D` named `Spawn*` | `spawn` | A `SpawnPoint` can belong to a team, or be free for all (`ffa`) |
| `WeaponSpawner` | `weapon X Y Z [NAME]` | No name gives a random weapon each time it fills |
| `HealthPack` | `health X Y Z` | X Y Z is the floor under the plus |
| `Barrel` | `barrel X Y Z` | X Y Z is the floor under the barrel |
| `FlagBase` | `flag X Y Z TEAM` | Capture the flag's base for `red` or `blue`, at most one each. X Y Z is the floor under the flag |
| `ControlPoint` | `point X Y Z` | A conquest point, up to 8, named A, B, C in scene order. X Y Z is the floor in its middle |
| `VehicleSpawner` | `vehicle X Y Z YAW [KIND]` | KIND is `car` (the default), `tank` or `plane`. Turn it about Y to aim it |
| `OmniLight3D` | `light` | Only changes how the client draws the map |
| `sky` metadata on the root | `sky night` | Same |

Every one of those can also be added with Add Node in the Scene dock. Random
weapon spawners pick from the server's `--weapons`, grenades included, and
spawners for weapons not in play stay empty. A `grenade` spawner tops players
up to 3 grenades as they walk over it.

In team modes a team spawns at its own spawns and those for any team. Free
for all and turkey hunt use every spawn, unless the map has free for all
spawns: then they use only those. Team bases make poor free for all spawns,
since everyone ends up at the ends of the map, so give a map with bases its
own free for all spawns through the middle.

Flags and points only matter in their own mode, and the client draws them only
then. Capture the flag won't start on a map without a flag for each team, nor
conquest on one without points. Walk shows them all.

A map's cost on the server goes with how many boxes crowd one spot, not how
many it has in total.

## Models

Weapon models are Blender files in `client/models_src/`, exported to
`client/models/NAME.glb` by `just export-models`. Commit both. NAME is the
weapon's name. A model has its grip at the origin, its barrel along Blender's
+Y, and empties named `Muzzle` (where tracers start) and `Sights` (its height
sets where aiming down the sights holds the gun).
