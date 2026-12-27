"""Writes the field of the zone many still: the prefab `block` (100 columns on a grid of 2 m under
one parent) and the scene with 400 blocks of it, 40 000 things that never move.

    python samples/feature-lab/many_still/tests/field.py

The output is the same each time. It lives under `tests/` because an export never packs it.
"""
import os

SIDE = 10  # columns along a side of a block
STEP = 2.0  # metres from one column to the next
BLOCKS = 20  # blocks along a side of the field
SIZE = SIDE * STEP

BLOCK = """//! atlas prefab 1
// 100 columns under one parent, whose place moves them all (written by tests/field.py).
{
  entities: [
    { id: "ent_block1", name: "Block", transform: {} },
%s  ],
  relations: [
%s  ],
}
"""

SCENE = """//! atlas scene 1
// Zone many still (SCL-2, MV-9): 40 000 columns that never move, which the graphics card keeps in
// blocks, and a camera that goes round over them (scripts/Orbit.as). The field is written by
// tests/field.py. F3 in the Scene and Game panels shows the frame time and what is drawn.
{
  entities: [
    { id: "ent_ground1", name: "Ground", transform: { position: [0.0, -0.5, 0.0] },
      Look: { r: 0.35, g: 0.42, b: 0.33, sx: 420.0, sy: 1.0, sz: 420.0 } },
    { id: "ent_signstill", name: "Sign: many still", transform: { position: [0.0, 8.0, 0.0], scale: [12.0, 12.0, 12.0] },
      Mesh: { path: "models/sign.glb", texture: "", color: [] } },
    { id: "ent_poststill", name: "Sign post: many still", transform: { position: [0.0, 4.0, 0.0] },
      Look: { r: 0.3, g: 0.25, b: 0.2, sx: 1.0, sy: 8.0, sz: 1.0 } },
    { id: "ent_camera1", name: "Camera", transform: { position: [0.0, 45.0, 120.0], rotation: [-0.17809353, 0.0, 0.0, 0.98401355] },
      Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 1000.0, ortho_height: 0.0 },
      Orbit: { radius: 120.0, height: 45.0, around: 40.0 } },
    { id: "ent_environment1", name: "Environment",
      Environment: { sun_altitude: 45.0, sun_azimuth: 30.0 } },
  ],
  instances: [
%s  ],
}
"""


def write(folder, path, text):
    path = os.path.join(folder, path)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="") as file:
        file.write(text)


def main():
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
    columns, parents = [], []
    for z in range(SIDE):
        for x in range(SIDE):
            name = f"ent_column{z}{x}"
            tall = 1.0 + (x * 7 + z * 3) % 5 * 0.75
            red, green = 0.45 + 0.05 * (x % 4), 0.5 + 0.05 * (z % 4)
            place = [(at + 0.5) * STEP - SIZE / 2 for at in (x, z)]
            columns.append(
                f'    {{ id: "{name}", name: "Column {z * SIDE + x + 1}", '
                f"transform: {{ position: [{place[0]}, {tall / 2}, {place[1]}] }},\n"
                f"      Look: {{ r: {red:.2f}, g: {green:.2f}, b: 0.55, sx: 0.8, sy: {tall}, sz: 0.8 }} }},\n")
            parents.append(f'    {{ kind: "parent", from: "{name}", to: "ent_block1" }},\n')
    write(folder, "prefabs/block.atl", BLOCK % ("".join(columns), "".join(parents)))
    blocks = []
    for z in range(BLOCKS):
        for x in range(BLOCKS):
            place = [(at + 0.5 - BLOCKS / 2) * SIZE for at in (x, z)]
            blocks.append(
                f'    {{ id: "ins_block{z:02}{x:02}", prefab: "block", overrides: [ {{ target: "ent_block1", '
                f'op: "set", path: "transform", value: {{ position: [{place[0]}, 0.0, {place[1]}] }} }} ] }},\n')
    write(folder, "scenes/main.atl", SCENE % "".join(blocks))


if __name__ == "__main__":
    main()
