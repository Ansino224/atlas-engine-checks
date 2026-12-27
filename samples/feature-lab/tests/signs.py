"""Writes the zone signs of the feature lab: one binary glTF per sign under `models/signs/`, a dark
board with the zone's word in raised white block letters (a 5 by 7 font drawn here), facing +Z
as glTF does. Own-made: no font file, no third-party asset.

    python samples/feature-lab/tests/signs.py

The output is byte-stable (fixed float formatting, sorted keys), so running it again changes
nothing unless a word or the font changes. A new zone adds its word to SIGNS and runs it once.
It lives under `tests/` because that folder is not content: an export never packs it.
"""
import json
import os
import struct
import sys

# The words of the signs: the file name and the text.
SIGNS = {
    "stairs": "STAIRS",
    "materials": "MATERIALS",
    "ice": "ICE",
    "glue": "GLUE",
    "rubber": "RUBBER",
    "platforms": "PLATFORMS",
    "teleport": "TELEPORT",
    "bounds": "BOUNDS",
    "anim": "ANIMATION",
    "sound": "SOUND",
    "crowd": "CROWD",
    "bodies": "BODIES",
    "menu": "MENU",
    "shiftlock": "SHIFT LOCK",
    "surfaces": "SURFACES",
}

# The zones that are a project of their own inside the lab, whose sign is their `models/sign.glb`.
OWN_PROJECTS = {
    "path_follow": "PATH FOLLOW",
    "joints": "JOINTS",
    "one_way": "ONE WAY",
    "behaviours": "BEHAVIOURS",
    "atlasscript": "ATLASSCRIPT",
    "loads": "LOADS",
    "many_still": "MANY STILL",
}

# A 5 by 7 font, top row first; "#" is a raised block.
FONT = {
    "A": [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "B": ["####.", "#...#", "#...#", "####.", "#...#", "#...#", "####."],
    "C": [".###.", "#...#", "#....", "#....", "#....", "#...#", ".###."],
    "D": ["####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####."],
    "E": ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
    "F": ["#####", "#....", "#....", "####.", "#....", "#....", "#...."],
    "G": [".###.", "#...#", "#....", "#.###", "#...#", "#...#", ".###."],
    "H": ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "I": ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "#####"],
    "J": ["..###", "...#.", "...#.", "...#.", "...#.", "#..#.", ".##.."],
    "K": ["#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#"],
    "L": ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
    "M": ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
    "N": ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"],
    "O": [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "P": ["####.", "#...#", "#...#", "####.", "#....", "#....", "#...."],
    "Q": [".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#"],
    "R": ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
    "S": [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
    "T": ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
    "U": ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "V": ["#...#", "#...#", "#...#", "#...#", "#...#", ".#.#.", "..#.."],
    "W": ["#...#", "#...#", "#...#", "#.#.#", "#.#.#", "##.##", "#...#"],
    "X": ["#...#", "#...#", ".#.#.", "..#..", ".#.#.", "#...#", "#...#"],
    "Y": ["#...#", "#...#", ".#.#.", "..#..", "..#..", "..#..", "..#.."],
    "Z": ["#####", "....#", "...#.", "..#..", ".#...", "#....", "#####"],
    " ": [".....", ".....", ".....", ".....", ".....", ".....", "....."],
}

# Metres: one block of a letter, the depth the letters stand out, the board's depth and margin.
CELL = 0.06
RAISE = 0.03
BOARD_DEPTH = 0.04
MARGIN = 0.12

# The six faces of a box: the normal and the four corners (unit cube, counter-clockwise seen
# from outside).
FACES = [
    ((1, 0, 0), [(1, 0, 0), (1, 1, 0), (1, 1, 1), (1, 0, 1)]),
    ((-1, 0, 0), [(0, 0, 0), (0, 0, 1), (0, 1, 1), (0, 1, 0)]),
    ((0, 1, 0), [(0, 1, 0), (0, 1, 1), (1, 1, 1), (1, 1, 0)]),
    ((0, -1, 0), [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]),
    ((0, 0, 1), [(0, 0, 1), (1, 0, 1), (1, 1, 1), (0, 1, 1)]),
    ((0, 0, -1), [(0, 0, 0), (0, 1, 0), (1, 1, 0), (1, 0, 0)]),
]


def box(low, high, positions, normals, indices, back=True):
    """Adds the box from `low` to `high` to the lists (without its -Z face unless `back`)."""
    for normal, corners in FACES if back else FACES[:5]:
        base = len(positions)
        for corner in corners:
            positions.append(tuple(low[i] + (high[i] - low[i]) * corner[i] for i in range(3)))
            normals.append(normal)
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3])


def runs(word):
    """The raised blocks of `word` as runs: (column, row, length), row 0 at the top."""
    out = []
    for at, letter in enumerate(word):
        rows = FONT[letter]
        for row, line in enumerate(rows):
            column = 0
            while column < 5:
                if line[column] != "#":
                    column += 1
                    continue
                start = column
                while column < 5 and line[column] == "#":
                    column += 1
                out.append((at * 6 + start, row, column - start))
    return out


def meshes(word):
    """The board and the letters of `word`: two (positions, normals, indices), centred on x,
    the board's back on z = 0 and its bottom on y = 0."""
    width = (len(word) * 6 - 1) * CELL
    height = 7 * CELL
    left = -width / 2 - MARGIN
    board = ([], [], [])
    box((left, 0.0, 0.0), (-left, height + 2 * MARGIN, BOARD_DEPTH), *board)
    letters = ([], [], [])
    for column, row, length in runs(word):
        x = -width / 2 + column * CELL
        y = MARGIN + (6 - row) * CELL
        box((x, y, BOARD_DEPTH), (x + length * CELL, y + CELL, BOARD_DEPTH + RAISE), *letters,
            back=False)
    return [board, letters]


def gltf(word):
    """The binary glTF (glb) of the sign of `word`."""
    blob = bytearray()
    views, accessors, primitives = [], [], []
    for part, (positions, normals, indices) in enumerate(meshes(word)):
        for data, kind in ((positions, "VEC3"), (normals, "VEC3")):
            offset = len(blob)
            for vector in data:
                blob += struct.pack("<3f", *vector)
            views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(blob) - offset})
            accessor = {"bufferView": len(views) - 1, "componentType": 5126,
                        "count": len(data), "type": kind}
            if data is positions:
                accessor["min"] = [min(round(v[i], 6) for v in data) for i in range(3)]
                accessor["max"] = [max(round(v[i], 6) for v in data) for i in range(3)]
            accessors.append(accessor)
        offset = len(blob)
        for index in indices:
            blob += struct.pack("<H", index)
        while len(blob) % 4:
            blob += b"\0"
        views.append({"buffer": 0, "byteOffset": offset, "byteLength": len(indices) * 2})
        accessors.append({"bufferView": len(views) - 1, "componentType": 5123,
                          "count": len(indices), "type": "SCALAR"})
        first = len(accessors) - 3
        primitives.append({"attributes": {"POSITION": first, "NORMAL": first + 1},
                           "indices": first + 2, "material": part})
    document = {
        "asset": {"version": "2.0", "generator": "atlas feature-lab signs.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "sign", "mesh": 0}],
        "meshes": [{"name": word.lower().replace(" ", "_"), "primitives": primitives}],
        "materials": [
            {"name": "board", "pbrMetallicRoughness": {
                "baseColorFactor": [0.08, 0.09, 0.11, 1.0], "metallicFactor": 0.0,
                "roughnessFactor": 0.9}},
            {"name": "letters", "pbrMetallicRoughness": {
                "baseColorFactor": [0.95, 0.95, 0.9, 1.0], "metallicFactor": 0.0,
                "roughnessFactor": 0.6}},
        ],
        "buffers": [{"byteLength": len(blob)}],
        "bufferViews": views,
        "accessors": accessors,
    }
    text = json.dumps(document, separators=(",", ":"), sort_keys=True).encode("ascii")
    text += b" " * (-len(text) % 4)
    chunks = struct.pack("<II", len(text), 0x4E4F534A) + text
    chunks += struct.pack("<II", len(blob), 0x004E4942) + bytes(blob)
    return struct.pack("<III", 0x46546C67, 2, 12 + len(chunks)) + chunks


def main():
    folder = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "models", "signs")
    os.makedirs(folder, exist_ok=True)
    for name, word in SIGNS.items():
        with open(os.path.join(folder, name + ".glb"), "wb") as file:
            file.write(gltf(word))
    for zone, word in OWN_PROJECTS.items():
        own = os.path.join(folder, "..", "..", zone, "models", "sign.glb")
        with open(own, "wb") as file:
            file.write(gltf(word))
    print(f"{len(SIGNS)} signs in {os.path.normpath(folder)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
