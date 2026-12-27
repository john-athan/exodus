"""The Exodus icon: four glass sheets, each cut along a peak, as in the opening artwork.

    blender -b --factory-startup -P assets/launch/icon.py -- icon-2048.png [pixels] [samples]
    magick icon-2048.png -resize 1024x1024 -depth 8 -strip assets/launch/icon.png

The picture is a full square. crates/app/src/icon.rs rounds the corners, adds the
rim and the shadow, and writes every size. Needs Blender 5 and nothing else.
"""

import math
import sys

import bmesh
import bpy
from mathutils import Vector

args = sys.argv[sys.argv.index("--") + 1 :]
OUT = args[0]
PIXELS = int(args[1]) if len(args) > 1 else 2048
SAMPLES = int(args[2]) if len(args) > 2 else 192

SHEETS = 4
GAP = 0.9  # between two sheets
THICK = 0.26
BASE = 3.0  # height of the flat tails; the foot of the glass is below the picture
WIDTH = 1.0  # of every peak
HEIGHTS = [1.5, 2.533, 3.567, 3.8]  # front to back; the last one only looks over the third
COLOURS = ["12e6e4", "0eb2ff", "0f3dff", "804fff"]  # front to back
SKY = ("c3d6ff", "eff3ff")  # bottom, top

FADE = 0.68  # how far the colour reaches down from the cut
AZIMUTH, ELEVATION = math.radians(-24), math.radians(5)
FRAME = 5.3
TARGET = Vector((0.25, 0, 5.35))


def rgb(code):
    c = [int(code[i : i + 2], 16) / 255 for i in (0, 2, 4)]
    return [x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c]


def towards_white(c, t):
    return [x + (1 - x) * t for x in c]


bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene


class Nodes:
    """A node tree in which arithmetic reads as arithmetic."""

    def __init__(self, tree):
        self.tree = tree

    def new(self, kind):
        return self.tree.nodes.new(kind)

    def link(self, a, b):
        self.tree.links.new(a, b)

    def math(self, op, *values):
        node = self.new("ShaderNodeMath")
        node.operation = op
        for socket, v in zip(node.inputs, values):
            if isinstance(v, (int, float)):
                socket.default_value = v
            else:
                self.link(v, socket)
        return node.outputs[0]

    def bell(self, u, centre=0.0, width=1.0):
        q = self.math("DIVIDE", self.math("SUBTRACT", u, centre), width)
        return self.math("EXPONENT", self.math("MULTIPLY", self.math("MULTIPLY", q, q), -0.5))

    def mix(self, factor, a, b):
        node = self.new("ShaderNodeMix")
        node.data_type = "RGBA"
        self.link(factor, node.inputs[0])
        node.inputs[6].default_value = (*a, 1)
        node.inputs[7].default_value = (*b, 1)
        return node.outputs[2]


def glass(i):
    """Clear glass, coloured under the cut and clearing downwards. The cut itself carries
    the light piped along the sheet, with white glints on the shoulders."""
    colour = rgb(COLOURS[i])
    material = bpy.data.materials.new(f"sheet {i}")
    material.use_nodes = True
    n = Nodes(material.node_tree)
    n.tree.nodes.clear()

    place = n.new("ShaderNodeSeparateXYZ")
    n.link(n.new("ShaderNodeTexCoord").outputs["Object"], place.inputs[0])
    u = n.math("DIVIDE", place.outputs["X"], WIDTH)
    top = n.math("ADD", n.math("MULTIPLY", n.bell(u), HEIGHTS[i]), BASE)
    below = n.math("EXPONENT", n.math("DIVIDE", n.math("SUBTRACT", place.outputs["Z"], top), FADE))
    amount = n.math("MINIMUM", n.math("MULTIPLY", below, 1.2 - 0.2 * i / (SHEETS - 1)), 1.0)

    body = n.new("ShaderNodeBsdfGlass")
    body.inputs["IOR"].default_value = 1.3
    body.inputs["Roughness"].default_value = 0
    n.link(n.mix(amount, (1, 1, 1), [max(x, 0.02) ** 0.5 for x in colour]), body.inputs["Color"])

    glints = n.math(
        "ADD",
        n.bell(u, 0.95, 0.2),
        n.math("ADD", n.math("MULTIPLY", n.bell(u, -0.75, 0.3), 0.55), n.math("MULTIPLY", n.bell(u, 2.3, 0.22), 0.6)),
    )
    cut = n.new("ShaderNodeEmission")
    n.link(n.mix(n.math("MULTIPLY", glints, 0.9), colour, towards_white(colour, 0.92)), cut.inputs["Color"])

    normal = n.new("ShaderNodeSeparateXYZ")
    n.link(n.new("ShaderNodeNewGeometry").outputs["Normal"], normal.inputs[0])
    is_cut = n.math("LESS_THAN", n.math("ABSOLUTE", normal.outputs["Y"]), 0.8)
    both = n.new("ShaderNodeMixShader")
    n.link(n.math("MULTIPLY", is_cut, 0.85), both.inputs[0])
    n.link(body.outputs[0], both.inputs[1])
    n.link(cut.outputs[0], both.inputs[2])
    n.link(both.outputs[0], n.new("ShaderNodeOutputMaterial").inputs["Surface"])
    return material


def sheet(i):
    half, steps = 7.0, 900
    y = (i - (SHEETS - 1) / 2) * GAP
    xs = [-half + 2 * half * k / steps for k in range(steps + 1)]
    outline = [(-half, 0)]
    outline += [(x, BASE + HEIGHTS[i] * math.exp(-0.5 * (x / WIDTH) ** 2)) for x in xs]
    outline += [(half, 0)]
    count = len(outline)
    points = [(x, y - THICK / 2, z) for x, z in outline] + [(x, y + THICK / 2, z) for x, z in outline]
    faces = [tuple(range(count)), tuple(range(2 * count - 1, count - 1, -1))]
    faces += [(k, k + count, (k + 1) % count + count, (k + 1) % count) for k in range(count)]
    mesh = bpy.data.meshes.new("sheet")
    mesh.from_pydata(points, [], faces)
    b = bmesh.new()
    b.from_mesh(mesh)
    bmesh.ops.recalc_face_normals(b, faces=b.faces)
    b.to_mesh(mesh)
    b.free()
    mesh.materials.append(glass(i))
    thing = bpy.data.objects.new("sheet", mesh)
    scene.collection.objects.link(thing)
    bevel = thing.modifiers.new("bevel", "BEVEL")
    bevel.width, bevel.segments = THICK * 0.22, 3
    bevel.limit_method, bevel.angle_limit = "ANGLE", math.radians(50)


def gradient(tree, coordinate, axis, low, high, start, end):
    n = Nodes(tree)
    split = n.new("ShaderNodeSeparateXYZ")
    n.link(n.new("ShaderNodeTexCoord").outputs[coordinate], split.inputs[0])
    ramp = n.new("ShaderNodeValToRGB")
    n.link(split.outputs[axis], ramp.inputs[0])
    for stop, colour, at in zip(ramp.color_ramp.elements, (low, high), (start, end)):
        stop.color, stop.position = (*rgb(colour), 1), at
    return ramp.outputs[0]


for i in range(SHEETS):
    sheet(i)

eye = Vector(
    (
        -math.sin(AZIMUTH) * math.cos(ELEVATION),
        -math.cos(AZIMUTH) * math.cos(ELEVATION),
        math.sin(ELEVATION),
    )
)

# What the glass stands in front of.
bpy.ops.mesh.primitive_plane_add(size=1)
sky = bpy.context.object
sky.location = TARGET - eye * 14
sky.rotation_euler = eye.to_track_quat("Z", "Y").to_euler()
sky.scale = (FRAME * 1.6,) * 3
material = bpy.data.materials.new("sky")
material.use_nodes = True
material.node_tree.nodes.clear()
n = Nodes(material.node_tree)
glow = n.new("ShaderNodeEmission")
n.link(gradient(n.tree, "Generated", "Y", *SKY, 0.2, 0.8), glow.inputs[0])
n.link(glow.outputs[0], n.new("ShaderNodeOutputMaterial").inputs[0])
sky.data.materials.append(material)

# What it reflects.
world = bpy.data.worlds.new("studio")
scene.world = world
world.use_nodes = True
background = world.node_tree.nodes["Background"]
world.node_tree.links.new(
    gradient(world.node_tree, "Generated", "Z", "dfe7ff", "f7f8ff", 0, 0.6), background.inputs[0]
)
background.inputs[1].default_value = 0.95

for place, size, power, colour in [
    ((9, 5, 12), (2.2, 9), 375, (1, 1, 1)),
    ((-6, 7, 11), (5, 2), 225, (0.85, 0.92, 1)),
    ((2, 12, 9), (12, 1), 150, (0.8, 0.85, 1)),
]:
    light = bpy.data.lights.new("softbox", "AREA")
    light.shape, light.energy, light.color = "RECTANGLE", power, colour
    light.size, light.size_y = size
    lamp = bpy.data.objects.new("softbox", light)
    lamp.location = place
    lamp.rotation_euler = (Vector((0, 0, 5)) - Vector(place)).to_track_quat("-Z", "Y").to_euler()
    lamp.visible_transmission = lamp.visible_camera = False
    scene.collection.objects.link(lamp)

lens = bpy.data.cameras.new("camera")
lens.type, lens.ortho_scale = "ORTHO", FRAME
camera = bpy.data.objects.new("camera", lens)
camera.location = TARGET + eye * 40
camera.rotation_euler = (-eye).to_track_quat("-Z", "Y").to_euler()
scene.collection.objects.link(camera)
scene.camera = camera

scene.render.engine = "CYCLES"
cycles = bpy.context.preferences.addons["cycles"].preferences
for kind in ("METAL", "OPTIX", "CUDA", "HIP"):
    try:
        cycles.compute_device_type = kind
    except TypeError:
        continue
    cycles.get_devices()
    for device in cycles.devices:
        device.use = device.type == kind
    scene.cycles.device = "GPU"
    break
scene.cycles.samples = SAMPLES
scene.cycles.use_denoising = True
scene.cycles.max_bounces = 40
scene.cycles.transmission_bounces = scene.cycles.transparent_max_bounces = 36
scene.cycles.glossy_bounces = 8
scene.cycles.sample_clamp_indirect = 6
scene.view_settings.view_transform = "Standard"
scene.render.resolution_x = scene.render.resolution_y = PIXELS
scene.render.image_settings.file_format = "PNG"
scene.render.image_settings.color_mode = "RGB"
scene.render.image_settings.color_depth = "16"
scene.render.filepath = OUT
bpy.ops.render.render(write_still=True)
