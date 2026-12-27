"""Writes the models of the root motion zone (`root_motion/models/`): `strider.glb`, a figure of
boxes whose clips move its root, and `sign.glb`, the zone's sign (the letters of `signs.py`).
Own-made, no third-party asset.

    python samples/feature-lab/tests/strider.py

The figure faces +Z as glTF does and its origin is the middle of a 1.84 m capsule, so the entity
with the `CharacterController` draws it itself. Its clips:

- `Patrol` (3 s): two metres forward in two seconds, then a quarter turn to the left in place;
  four times round is a square.
- `March` (1 s): one metre forward.

The output is byte-stable: every number is rounded before it is written.
"""
import json
import math
import os
import struct
import sys

import signs

# The joints: name, parent, place in the parent (metres). The hips are the root.
JOINTS = [
    ("Hips", None, (0.0, 0.03, 0.0)),
    ("LegL", 0, (0.12, 0.0, 0.0)),
    ("LegR", 0, (-0.12, 0.0, 0.0)),
    ("ArmL", 0, (0.28, 0.5, 0.0)),
    ("ArmR", 0, (-0.28, 0.5, 0.0)),
]

# The boxes: the joint each follows, its low and its high corner in model space.
BOXES = [
    (0, (-0.2, 0.0, -0.12), (0.2, 0.55, 0.12)),
    (0, (-0.11, 0.6, -0.11), (0.11, 0.84, 0.13)),
    (0, (-0.07, 0.7, 0.13), (0.07, 0.75, 0.16)),
    (1, (0.03, -0.92, -0.09), (0.19, 0.0, 0.11)),
    (2, (-0.19, -0.92, -0.09), (-0.03, 0.0, 0.11)),
    (3, (0.22, -0.05, -0.06), (0.33, 0.53, 0.06)),
    (4, (-0.33, -0.05, -0.06), (-0.22, 0.53, 0.06)),
]

# Radians a limb swings: in a step forward, and stepping in place.
STEP = 0.5
SHUFFLE = 0.2


def about(axis, angle):
    """The quaternion (x, y, z, w) of `angle` radians about `axis` (0 is x, 1 is y)."""
    out = [0.0, 0.0, 0.0, round(math.cos(angle / 2), 7)]
    out[axis] = round(math.sin(angle / 2), 7)
    return tuple(out)


def swings(steps):
    """The limb rotations of one-second cycles, each swinging as far as its entry of `steps`."""
    times, angles = [0.0], [0.0]
    for second, reach in enumerate(steps):
        for quarter, way in ((1, 1.0), (2, 0.0), (3, -1.0), (4, 0.0)):
            times.append(second + quarter / 4)
            angles.append(way * reach)
    return times, angles


def clip(name, place, turn, steps):
    """A clip: the hips' keys (time, metres forward), their turn keys (time, radians about y) and
    the limbs' swing; a leg and the arm of the other side go together."""
    hips = JOINTS[0][2]
    tracks = [
        (0, "translation", [t for t, _ in place], [(0.0, hips[1], z) for _, z in place]),
        (0, "rotation", [t for t, _ in turn], [about(1, a) for _, a in turn]),
    ]
    times, angles = swings(steps)
    for joint, way in ((1, 1.0), (2, -1.0), (3, -1.0), (4, 1.0)):
        tracks.append((joint, "rotation", times, [about(0, way * a) for a in angles]))
    return name, tracks


CLIPS = [
    clip("Patrol", [(0.0, 0.0), (2.0, 2.0), (3.0, 2.0)],
         [(0.0, 0.0), (2.0, 0.0), (3.0, math.pi / 2)], [STEP, STEP, SHUFFLE]),
    clip("March", [(0.0, 0.0), (1.0, 1.0)], [(0.0, 0.0), (1.0, 0.0)], [STEP]),
]


class Blob:
    """The binary chunk, with a view and an accessor per array."""

    def __init__(self):
        self.data, self.views, self.accessors = bytearray(), [], []

    def add(self, rows, kind, code, component, bounds=False):
        """Adds `rows` (tuples) and returns the accessor's index."""
        offset = len(self.data)
        for row in rows:
            self.data += struct.pack(f"<{len(row)}{code}", *row)
        self.views.append({"buffer": 0, "byteOffset": offset,
                           "byteLength": len(self.data) - offset})
        while len(self.data) % 4:
            self.data += b"\0"
        accessor = {"bufferView": len(self.views) - 1, "componentType": component,
                    "count": len(rows), "type": kind}
        if bounds:
            accessor["min"] = [min(column) for column in zip(*rows)]
            accessor["max"] = [max(column) for column in zip(*rows)]
        self.accessors.append(accessor)
        return len(self.accessors) - 1

    def floats(self, rows, kind, bounds=False):
        """Adds rows of 32-bit floats."""
        return self.add(rows, kind, "f", 5126, bounds)


def strider():
    """The binary glTF (glb) of the figure."""
    blob = Blob()
    positions, normals, indices, joints = [], [], [], []
    for joint, low, high in BOXES:
        signs.box(low, high, positions, normals, indices)
        joints += [(joint, 0, 0, 0)] * (len(positions) - len(joints))
    attributes = {
        "POSITION": blob.floats(positions, "VEC3", True),
        "NORMAL": blob.floats(normals, "VEC3"),
        "JOINTS_0": blob.add(joints, "VEC4", "H", 5123),
        "WEIGHTS_0": blob.floats([(1.0, 0.0, 0.0, 0.0)] * len(joints), "VEC4"),
    }
    faces = blob.add([(i,) for i in indices], "SCALAR", "H", 5123)
    nodes, binds = [{"name": "Strider", "mesh": 0, "skin": 0}], []
    for at, (name, parent, place) in enumerate(JOINTS):
        node = {"name": name, "translation": list(place)}
        children = [i + 1 for i, joint in enumerate(JOINTS) if joint[1] == at]
        if children:
            node["children"] = children
        nodes.append(node)
        above = JOINTS[parent][2] if parent is not None else (0.0, 0.0, 0.0)
        x, y, z = (round(-(place[i] + above[i]), 7) for i in range(3))
        binds.append((1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0))
    animations = []
    for name, tracks in CLIPS:
        samplers, channels = [], []
        for joint, path, times, values in tracks:
            samplers.append({
                "input": blob.floats([(t,) for t in times], "SCALAR", True),
                "output": blob.floats(values, "VEC3" if path == "translation" else "VEC4"),
                "interpolation": "LINEAR"})
            channels.append({"sampler": len(samplers) - 1,
                             "target": {"node": joint + 1, "path": path}})
        animations.append({"name": name, "samplers": samplers, "channels": channels})
    binds = blob.floats(binds, "MAT4")
    document = {
        "asset": {"version": "2.0", "generator": "atlas feature-lab strider.py"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": nodes,
        "meshes": [{"name": "Strider", "primitives": [
            {"attributes": attributes, "indices": faces, "material": 0}]}],
        "skins": [{"name": "Strider", "joints": list(range(1, len(JOINTS) + 1)),
                   "inverseBindMatrices": binds}],
        "materials": [{"name": "Strider", "pbrMetallicRoughness": {
            "baseColorFactor": [0.85, 0.45, 0.15, 1.0], "metallicFactor": 0.0,
            "roughnessFactor": 0.8}}],
        "animations": animations,
        "buffers": [{"byteLength": len(blob.data)}],
        "bufferViews": blob.views,
        "accessors": blob.accessors,
    }
    text = json.dumps(document, separators=(",", ":"), sort_keys=True).encode("ascii")
    text += b" " * (-len(text) % 4)
    chunks = struct.pack("<II", len(text), 0x4E4F534A) + text
    chunks += struct.pack("<II", len(blob.data), 0x004E4942) + bytes(blob.data)
    return struct.pack("<III", 0x46546C67, 2, 12 + len(chunks)) + chunks


def main():
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "root_motion", "models")
    os.makedirs(folder, exist_ok=True)
    for name, data in (("strider", strider()), ("sign", signs.gltf("ROOT MOTION"))):
        with open(os.path.join(folder, name + ".glb"), "wb") as file:
            file.write(data)
    print(f"2 models in {os.path.normpath(folder)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
