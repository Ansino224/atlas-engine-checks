"""Independent reference of the world hash v6 (typed columns, levels and periods) of atlas-replay.

Usage: python world_hash_v6.py   (prints the digests the Rust golden tests pin)

Nothing here is shared with the Rust code: it re-implements FNV-1a, the version 2 state hasher of
atlas-math, the per-word digest and the SplitMix finaliser from the written format
(docs/modules/atlas-replay.md, "World hash v6").
"""
import struct

M = (1 << 64) - 1
MIX = 0x9E3779B97F4A7C15
K = [0x9E3779B97F4A7C15, 0xC2B2AE3D27D4EB4F, 0x165667B19E3779F9, 0x27D4EB2F165667C5]
INIT = [0x243F6A8885A308D3, 0x13198A2E03707344, 0xA4093822299F31D0, 0x082EFA98EC4E6C89]
CANON_NAN = 0x7FF8000000000000


def rotl(x, n):
    return ((x << n) | (x >> (64 - n))) & M


def fnv1a64(data):
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & M
    return h


def state_hash(words):
    """atlas_math::StateHasher (version 2) over a sequence of u64 writes."""
    data = b"".join(struct.pack("<Q", w) for w in words)
    lanes = list(INIT)
    total = len(data)
    padded = data + b"\0" * (-len(data) % 32)
    for off in range(0, len(padded), 32):
        for lane in range(4):
            w = struct.unpack_from("<Q", padded, off + 8 * lane)[0]
            lanes[lane] = (rotl((lanes[lane] ^ (w * K[lane] & M)), 29) * K[(lane + 1) & 3]) & M
    h = lanes[0] ^ rotl(lanes[1], 16) ^ rotl(lanes[2], 32) ^ rotl(lanes[3], 48)
    h = (h + total * K[0]) & M
    for _ in range(2):
        h ^= h >> 32
        h = (h * 0xD6E8FEB86659FD93) & M
    return h ^ (h >> 32)


def finalize(z):
    z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & M
    z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & M
    return z ^ (z >> 31)


def float_bits(x):
    if x != x:
        return CANON_NAN
    if x == 0.0:
        return 0
    return struct.unpack("<Q", struct.pack("<d", x))[0]


def digest(seed, words):
    s = seed
    for w in words:
        x = ((s ^ w) * MIX) & M
        s = x ^ (x >> 29)
    return s


class Acc:
    def __init__(self):
        self.count = self.sum = self.spread = 0

    def add(self, contribution):
        self.count += 1
        self.sum = (self.sum + contribution) & M
        self.spread = (self.spread + finalize(contribution ^ MIX)) & M


DISABLED = 0x6469_7361_626C_6564  # "disabled" in ASCII


LEVEL = 0x7369_6D6C_6576_656C  # "simlevel" in ASCII
PERIODS = (1, 4, 16, 64, 0)  # Active, Simplified, Statistical, Dormant, Frozen


def world_hash_v6(entities, columns, disabled=(), levels=None, periods=PERIODS):
    """entities: [(index, generation)]; columns: {name: {entity position: [u64 words]}};
    disabled: (name, entity position) pairs whose component is switched off;
    levels: {entity position: level number}, 0 (Active) when it is not there."""
    ent = Acc()
    keys = [(i << 32) | g for i, g in entities]
    for pos, key in enumerate(keys):
        k = finalize(key)
        level = (levels or {}).get(pos, 0)
        ent.add(finalize(k ^ (LEVEL + level)) if level else k)
    words = [6, *periods, ent.count, ent.sum, ent.spread]
    present = []
    for name in sorted(columns):
        acc = Acc()
        type_id = fnv1a64(name.encode())
        for pos, vals in columns[name].items():
            z = (digest(type_id, vals) + finalize(keys[pos])) & M
            if (name, pos) in disabled:
                z ^= DISABLED
            acc.add(finalize(z))
        if acc.count:
            present.append((type_id, acc))
    words.append(len(present))
    for type_id, acc in present:
        words += [type_id, acc.count, acc.sum, acc.spread]
    return state_hash(words)


if __name__ == "__main__":
    fb = float_bits
    # The golden world of hash_tests.rs: e0 = (Pos{1,2}, Hp{10}), e1 = (Pos{3,4}).
    golden = world_hash_v6(
        [(0, 0), (1, 0)],
        {"Pos": {0: [fb(1.0), fb(2.0)], 1: [fb(3.0), fb(4.0)]}, "Hp": {0: [10]}},
    )
    print(f"golden world: {golden:#018x}")
    # The golden world with Hp switched off on e0.
    off = world_hash_v6(
        [(0, 0), (1, 0)],
        {"Pos": {0: [fb(1.0), fb(2.0)], 1: [fb(3.0), fb(4.0)]}, "Hp": {0: [10]}},
        {("Hp", 0)},
    )
    print(f"disabled Hp:  {off:#018x}")
    # A reused slot: one entity with index 0 and generation 1 (spawn, despawn, spawn again).
    reused = world_hash_v6([(0, 1)], {"Pos": {0: [fb(3.0), fb(4.0)]}})
    print(f"reused slot:  {reused:#018x}")
    print(f"empty world:  {world_hash_v6([], {}):#018x}")
    # The golden world with its second entity at Dormant (level 3).
    pos_hp = {"Pos": {0: [fb(1.0), fb(2.0)], 1: [fb(3.0), fb(4.0)]}, "Hp": {0: [10]}}
    dormant = world_hash_v6([(0, 0), (1, 0)], pos_hp, levels={1: 3})
    print(f"dormant e1:   {dormant:#018x}")
    # The golden world with a period of 3 for Simplified, which nobody has.
    period = world_hash_v6([(0, 0), (1, 0)], pos_hp, periods=(1, 3, 16, 64, 0))
    print(f"period of 3:  {period:#018x}")
