---
name: maps
description: Create or change a LANsgibbing map, or a Map tab blueprint, from a description. Use when asked to build a new map, add or move cover, ramps, buildings, spawns, weapon or vehicle spawners, health packs or barrels on an existing map, make or reuse a blueprint, or fix a map that won't export or load.
---

# Making and changing maps

A map has two files, and only one is the source:

- `client/maps_src/NAME.tscn` is the Godot scene. Edit this.
- `maps/NAME.map` is the text the server loads, written by `just export-map NAME`. Never edit it by hand. Its header says so, and the next export overwrites it.

Blueprints are scenes in `client/maps_src/blueprints/` that maps instance. Changing one changes every map that uses it, after those maps are re-exported.

Read the "Maps" section of `protocol/PROTOCOL.md` for the format and its limits, and the comment at the top of `client/tools/map_export.gd` for which nodes become what. Both are short. Don't repeat their contents to the user; look things up there.

## What a scene may contain

| Node | Becomes |
|---|---|
| `CSGBox3D` (or `MeshInstance3D` with a `BoxMesh`) | box. Any rotation; quarter turns export axis-aligned, which collides faster |
| other `MeshInstance3D` with a mesh (`PrismMesh` wedge, `CylinderMesh` pillar, `ArrayMesh`) | convex hull: at most 32 faces and 64 vertices, so a cylinder wants `rings = 0` and 30 sides or fewer |
| `SpawnPoint` node (`tools/spawn_point.gd`, `team` -1 any, 0 red, 1 blue), or a `Marker3D` named `Spawn*` | spawn, facing its Y rotation |
| `WeaponSpawner` (`tools/weapon_spawner.gd`, `weapon` ID from `P.WEAPONS`, or none for random) | weapon spawner |
| `VehicleSpawner` (`tools/vehicle_spawner.gd`, `kind`) | vehicle spawner; origin is the ground under the vehicle |
| `HealthPack`, `Barrel` (`tools/health_pack.gd`, `tools/barrel.gd`) | health pack, barrel, standing on their origin |
| an instanced scene (a blueprint) | whatever is inside it |
| `OmniLight3D` | light, drawn by clients only: its `omni_range` (at most 50 m) and `light_color`, up to 128 |
| `sky` metadata `"night"` on the scene root | `sky night`: dark sky and dim moon, so the map's lights carry it |
| plain `Node3D` | nothing; use them to group (`Walls`, `Cover`, `Spawns`, ...) |
| any of the above with `decor` metadata `true` (`metadata/decor = true` in a `.tscn`), or under a node with it | boxes and hulls in it become decoration: drawn, but nothing collides with them and they don't widen the play area |

A block's colour is a `StandardMaterial3D` with `albedo_color`, one per block, never shared. The play area is the X/Z extent of all boxes and the floor is y = 0, so a map needs a floor only where it wants something other than y = 0.

Sizes to design around (from PROTOCOL.md "Shared constants"): a player is 0.8 m wide and 1.8 m tall (1.1 m crouched), jumps about 1.2 m, a crouch jump reaches higher, and walks up steps and slopes of 0.3 m per input. A 2 m rise over 6 m (`RAMP_SIZE` and `RAMP_PITCH` in `addons/map_editor/map_editor.gd`) is a comfortable ramp. Cover that hides a crouched player is about 1.1 m tall; a standing one, 1.8 m or more.

## How to write the scene

**Small changes** to an existing scene (move a box, add a few spawners): edit the `.tscn` directly. Copy the shape of a neighbouring node of the same kind, including its `ext_resource` script line. Leave out `unique_id=` on new nodes; Godot adds one. Every `.tscn` node needs a unique name among its siblings.

**New maps or anything big**: write a throwaway GDScript in the scratchpad that builds the scene in code and saves it, then run it with `godot --headless --path client --script /abs/path/build.gd`. The script `extends SceneTree`, does its work in `_initialize()` and ends with `quit()`; preload the node scripts by their `res://tools/...` paths. Build nodes, set `owner = root` on every node (or it isn't saved), `PackedScene.pack(root)`, `ResourceSaver.save(packed, "res://maps_src/NAME.tscn")`. Code gets rotations, symmetry and repetition right where hand-written text doesn't. `_new_map` in `addons/map_editor/map_editor.gd` is a working example of building and saving a map scene. Keep the script out of the repo unless the user wants it.

**Hand-written `Transform3D` is row-major.** `Transform3D(a..i, x, y, z)` lists the basis row by row. A yaw of θ is `Transform3D(cos θ, 0, sin θ, 0, 1, 0, -sin θ, 0, cos θ, x, y, z)`. Writing columns mirrors every rotation, and nothing errors: ramps tilt the wrong way and spawns face backwards. Building in code with `Basis.from_euler` avoids this.

**Blueprints**: to make one by script, build a `Node3D` root with its origin at the bottom middle of the piece, save it under `res://maps_src/blueprints/NAME.tscn`, and place it in maps with `load(path).instantiate(PackedScene.GEN_EDIT_STATE_INSTANCE)`, setting `owner` on the instance only, never on its children. In a `.tscn` an instance is an `ext_resource type="PackedScene"` plus `[node name="X" parent="..." instance=ExtResource("id")]` with a `transform`. After changing a blueprint, re-export every map that uses it (`rg -l blueprints/NAME client/maps_src`).

Don't open the editor on the real `client/` (it rewrites `project.godot`). `--script` runs are fine.

## Check it

Do all of these before calling a map done:

1. Export: `just export-map NAME` (from the repo root). It fails with the node's name for a concave hull, a sheared box, missing spawns or an unknown weapon.
2. Load: `cd server && timeout 3 cargo run -q --bin lansgibbing-server -- --map ../maps/NAME.map --no-db --no-admin --lobby 0 --bind 127.0.0.1:7786`. A rejected map exits at once with `can't load map ...: line N: reason` (a spawn inside a box, out of bounds, too many boxes). Exiting from the timeout means it loaded.
3. Tests: `cd server && cargo test --lib map` runs `grid_matches_testing_every_box` over every file in `maps/`.
4. Play: `just bot-ladder 2 --maps NAME --time-limit 120 --db SCRATCH/ladder.db --out SCRATCH/ladder` runs two bot-only rounds in a few seconds. Always pass `--db` and `--out` in the scratchpad: the defaults are the user's real bot ratings in `data/bot-ladder.db` and `dist/bot-ladder/`. Bots navigate with the same movement code as players, so kills spread across the map and no errors mean the layout is walkable. A spawn or pickup the bots never reach is a sign it's sealed off or needs a jump nobody can make.
5. Look: `just record-map NAME 8 dist/NAME.mp4` records a round from a circling camera, off screen. Pull a few frames with `ffmpeg -ss T -i dist/NAME.mp4 -frames:v 1 f.png` and read them. Check ramps lean the way you meant and spawns face into the map. For quick stills, the memory note on Godot screenshots via Xvfb has the recipe.

Commit both the `.tscn` and the `.map` (and any blueprint scenes), on main. Check `git diff client/project.godot` first; it should be empty.

## Changing a map someone made in the editor

Read the scene's groups first (`rg -n '^\[node' client/maps_src/NAME.tscn`) and keep its naming and grouping. Keep its palette (the `palette` metadata on the root) when colouring new blocks. If a box looks wrong in the `.map` but right in the scene, re-export before hunting for a bug; the `.map` may be stale.
