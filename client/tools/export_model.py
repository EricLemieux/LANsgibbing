# Exports the open .blend to the .glb named after `--`, for the client to load
# at run time (models.gd). Run by `just export-models`:
#   blender -b client/models_src/pistol.blend --python client/tools/export_model.py -- client/models/pistol.glb
import sys

import bpy

out = sys.argv[sys.argv.index("--") + 1]
bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_yup=True, export_apply=True)
