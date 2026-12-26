"""Regenerates the binary fixtures of atlas-image: `python make_fixtures.py` in this folder (plain python: Pillow lives in the user site, which -I hides).

corpus.bin   zlib streams made by Python's zlib with their expected output.
             Layout, repeated: u32be zlib length, zlib bytes, u32be raw length, raw bytes.
*.png/*.rgba PNG files (made by Pillow or by the filter writer below) and the RGBA pixels
             they must decode to.
"""
import random
import struct
import zlib

random.seed(20261031)


def corpus():
    cases = [b"", b"a", b"abcabcabcabc", b"hello hello hello hello hello"]
    cases.append(b"a" * 100_000)
    cases.append(bytes(range(256)) * 40)
    text = (
        b"It is a truth universally acknowledged, that a single man in possession of a good "
        b"fortune, must be in want of a wife. "
    ) * 60
    cases.append(text)
    cases.append(bytes(random.randrange(256) for _ in range(5000)))
    cases.append(bytes(random.choice(b"AAAAAABBBC") for _ in range(30_000)))
    cases.append(bytes(random.randrange(256) for _ in range(70_000)))
    out = bytearray()

    def add(raw, packed):
        out.extend(struct.pack(">I", len(packed)) + packed)
        out.extend(struct.pack(">I", len(raw)) + raw)

    for raw in cases:
        for level in (0, 1, 6, 9):
            add(raw, zlib.compress(raw, level))
        for strategy in (zlib.Z_FIXED, zlib.Z_HUFFMAN_ONLY, zlib.Z_RLE, zlib.Z_FILTERED):
            c = zlib.compressobj(6, zlib.DEFLATED, 15, 8, strategy)
            add(raw, c.compress(raw) + c.flush())
    return bytes(out)


def chunk(name, body):
    crc = zlib.crc32(name + body) & 0xFFFFFFFF
    return struct.pack(">I", len(body)) + name + body + struct.pack(">I", crc)


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def filter_row(kind, row, prev, bpp):
    out = bytearray()
    for i, x in enumerate(row):
        a = row[i - bpp] if i >= bpp else 0
        b = prev[i]
        c = prev[i - bpp] if i >= bpp else 0
        pred = [0, a, b, (a + b) // 2, paeth(a, b, c)][kind]
        out.append((x - pred) & 255)
    return bytes([kind]) + bytes(out)


def filtered_png(width, height, channels, color, pixels, split):
    """Rows use filters 0,1,2,3,4,0,... and the data is cut into several IDAT chunks."""
    stride = width * channels
    raw = bytearray()
    prev = bytes(stride)
    for y in range(height):
        row = pixels[y * stride:(y + 1) * stride]
        raw += filter_row(y % 5, row, prev, channels)
        prev = row
    packed = zlib.compress(bytes(raw), 9)
    out = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, color, 0, 0, 0))
    for i in range(0, len(packed), split):
        out += chunk(b"IDAT", packed[i:i + split])
    return out + chunk(b"IEND", b"")


def pattern(width, height, channels):
    return bytes(
        (x * 9 + y * 5 + c * 61 + (x * y) % 7) & 255
        for y in range(height)
        for x in range(width)
        for c in range(channels)
    )


# ---- bit depths, colour keys and Adam7 (own writer, expected from the PNG rule and Pillow) ----

RANDOM = random.Random(20261101)  # its own stream: the corpus above keeps its seed
# (x start, y start, x step, y step) of the seven Adam7 passes (RFC 2083, section 2.2).
ADAM7 = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
CHANNELS = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
DEPTHS = {0: (1, 2, 4, 8, 16), 2: (8, 16), 3: (1, 2, 4, 8), 4: (8, 16), 6: (8, 16)}


def pack_values(values, depth):
    """One row of samples as bytes: 16-bit big-endian, 8-bit as is, 1/2/4-bit packed from the
    most significant bit and padded to a whole byte."""
    if depth == 16:
        return b"".join(struct.pack(">H", v) for v in values)
    if depth == 8:
        return bytes(values)
    out = bytearray((len(values) * depth + 7) // 8)
    for i, v in enumerate(values):
        bit = i * depth
        out[bit // 8] |= v << (8 - depth - bit % 8)
    return bytes(out)


def write_png(width, height, color, depth, rows, interlaced=False, extra=b"", shift=0):
    """rows: height lists of samples (channels interleaved). Filters cycle 0..4 over the rows of
    each pass; `shift` changes the phase. Empty Adam7 passes have no rows and no filter bytes."""
    channels = CHANNELS[color]
    bpp = max(1, (channels * depth + 7) // 8)
    raw = bytearray()
    for x0, y0, dx, dy in ADAM7 if interlaced else [(0, 0, 1, 1)]:
        xs = range(x0, width, dx)
        ys = range(y0, height, dy)
        if not xs or not ys:
            continue
        prev = bytes((len(xs) * channels * depth + 7) // 8)
        for n, y in enumerate(ys):
            values = [s for x in xs for s in rows[y][x * channels:(x + 1) * channels]]
            row = pack_values(values, depth)
            raw += filter_row((n + shift) % 5, row, prev, bpp)
            prev = row
    header = struct.pack(">IIBBBBB", width, height, depth, color, 0, 0, 1 if interlaced else 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + extra
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )


def reduce_sample(value, depth):
    """8-bit value of a sample: 16-bit keeps the high byte, 1/2/4-bit scales to 0..255."""
    if depth == 16:
        return value >> 8
    if depth == 8:
        return value
    return value * 255 // ((1 << depth) - 1)


def expected_rgba(color, depth, width, height, rows, palette=None, alphas=(), key=None):
    """The RGBA bytes the PNG rule gives (independent of the decoder under test)."""
    channels = CHANNELS[color]
    out = bytearray()
    for y in range(height):
        for x in range(width):
            s = rows[y][x * channels:(x + 1) * channels]
            if color == 3:
                r, g, b = palette[s[0]]
                out += bytes([r, g, b, alphas[s[0]] if s[0] < len(alphas) else 255])
            elif color == 0:
                g = reduce_sample(s[0], depth)
                a = 0 if key is not None and s[0] == key else 255
                out += bytes([g, g, g, a])
            elif color == 4:
                g = reduce_sample(s[0], depth)
                out += bytes([g, g, g, reduce_sample(s[1], depth)])
            elif color == 2:
                r, g, b = (reduce_sample(v, depth) for v in s)
                a = 0 if key is not None and tuple(s) == tuple(key) else 255
                out += bytes([r, g, b, a])
            else:
                out += bytes(reduce_sample(v, depth) for v in s)
    return bytes(out)


def random_rows(width, height, channels, top):
    return [[RANDOM.randrange(top) for _ in range(width * channels)] for _ in range(height)]


def depth_fixtures():
    """Every colour type and depth, plain and Adam7, plus colour keys and tiny interlaced
    images. Written to tests/data/depths/. Pillow reads each file; where its RGBA reading
    agrees with the PNG rule the file is checked against it, where it does not (16-bit gray
    is clamped, not reduced; colour keys of 16-bit and sub-byte images are not applied) the
    rule is the expected output and the script says so."""
    import io
    from PIL import Image

    import os

    os.makedirs("depths", exist_ok=True)
    pillow_differs = []
    count = 0

    def emit(name, png, rgba):
        nonlocal count
        count += 1
        open(os.path.join("depths", name + ".png"), "wb").write(png)
        open(os.path.join("depths", name + ".rgba"), "wb").write(rgba)
        pillow = Image.open(io.BytesIO(png)).convert("RGBA").tobytes()
        if pillow != rgba:
            pillow_differs.append(name)

    width, height = 13, 9
    for color, depths in DEPTHS.items():
        for depth in depths:
            for interlaced in (False, True):
                tag = "a7" if interlaced else "seq"
                if color == 3:
                    count_entries = RANDOM.randrange(1, (1 << depth) + 1)
                    palette = [(RANDOM.randrange(256), RANDOM.randrange(256), RANDOM.randrange(256)) for _ in range(count_entries)]
                    alphas = bytes(RANDOM.randrange(256) for _ in range(RANDOM.randrange(1, count_entries + 1)))
                    rows = random_rows(width, height, 1, count_entries)
                    png = write_png(width, height, 3, depth, rows, interlaced, extra=(
                        chunk(b"PLTE", bytes(c for rgb in palette for c in rgb))
                        + chunk(b"tRNS", alphas)
                    ), shift=depth)
                    rgba = expected_rgba(3, depth, width, height, rows, palette, alphas)
                else:
                    channels = CHANNELS[color]
                    rows = random_rows(width, height, channels, 1 << depth)
                    key = None
                    extra = b""
                    if color in (0, 2) and not interlaced:
                        # The key is the first pixel; the second pixel shares its high byte and
                        # differs in the low byte, so the comparison must use the file depth.
                        key = rows[0][0] if color == 0 else tuple(rows[0][0:3])
                        if depth == 16:
                            second = channels  # first sample of the second pixel
                            rows[0][second] = (rows[0][0] & 0xFF00) | ((rows[0][0] + 1) & 0xFF)
                        extra = chunk(b"tRNS", struct.pack(">H", key) if color == 0 else struct.pack(">HHH", *key))
                        name = f"key_c{color}_d{depth}"
                        rgba = expected_rgba(color, depth, width, height, rows, key=key)
                        emit(name, write_png(width, height, color, depth, rows, False, extra=extra), rgba)
                    rgba = expected_rgba(color, depth, width, height, rows)
                    png = write_png(width, height, color, depth, rows, interlaced, shift=depth)
                emit(f"c{color}_d{depth}_{tag}", png, rgba)
    # Tiny interlaced images: most Adam7 passes are empty.
    for width, height in [(1, 1), (2, 2), (3, 5)]:
        rows = random_rows(width, height, 4, 256)
        emit(f"tiny_{width}x{height}_c6_d8_a7", write_png(width, height, 6, 8, rows, True), expected_rgba(6, 8, width, height, rows))
        rows = random_rows(width, height, 1, 16)
        palette = [(i * 16, 255 - i * 16, i * 7) for i in range(16)]
        alphas = bytes(range(0, 256, 17))
        png = write_png(width, height, 3, 4, rows, True, extra=chunk(b"PLTE", bytes(c for rgb in palette for c in rgb)) + chunk(b"tRNS", alphas))
        emit(f"tiny_{width}x{height}_c3_d4_a7", png, expected_rgba(3, 4, width, height, rows, palette, alphas))
    print(f"{count} depth fixtures; Pillow reads differently (the PNG rule is the expected output): {pillow_differs}")
    # The atlas-import fixture: an interlaced 4-bit palette image.
    importer = os.path.join("..", "..", "..", "..", "framework", "atlas-import", "tests", "data")
    for ext in ("png", "rgba"):
        open(os.path.join(importer, "low_depth_interlaced." + ext), "wb").write(
            open(os.path.join("depths", "c3_d4_a7." + ext), "rb").read()
        )


def main():
    open("corpus.bin", "wb").write(corpus())
    from PIL import Image

    w, h = 37, 23
    rgba = pattern(w, h, 4)
    rgb = pattern(w, h, 3)
    gray = pattern(w, h, 1)
    graya = pattern(w, h, 2)
    # A multi-IDAT file with every filter type, for 3 and 1 channels.
    open("filters_rgb.png", "wb").write(filtered_png(w, h, 3, 2, rgb, 64))
    open("filters_rgb.rgba", "wb").write(b"".join(rgb[i:i + 3] + b"\xff" for i in range(0, len(rgb), 3)))
    open("filters_gray.png", "wb").write(filtered_png(w, h, 1, 0, gray, 50))
    open("filters_gray.rgba", "wb").write(b"".join(bytes([g, g, g, 255]) for g in gray))
    # Pillow files.
    Image.frombytes("RGBA", (w, h), rgba).save("pillow_rgba.png", optimize=True)
    open("pillow_rgba.rgba", "wb").write(rgba)
    Image.frombytes("RGB", (w, h), rgb).save("pillow_rgb.png")
    open("pillow_rgb.rgba", "wb").write(b"".join(rgb[i:i + 3] + b"\xff" for i in range(0, len(rgb), 3)))
    Image.frombytes("L", (w, h), gray).save("pillow_gray.png")
    open("pillow_gray.rgba", "wb").write(b"".join(bytes([g, g, g, 255]) for g in gray))
    Image.frombytes("LA", (w, h), graya).save("pillow_graya.png")
    open("pillow_graya.rgba", "wb").write(b"".join(bytes([graya[i]] * 3 + [graya[i + 1]]) for i in range(0, len(graya), 2)))
    # Palette with a transparency table.
    pal = Image.new("P", (w, h))
    palette = []
    for i in range(256):
        palette += [i, 255 - i, (i * 37) & 255]
    pal.putpalette(palette)
    idx = bytes(((x + y * 3) % 16) * 17 for y in range(h) for x in range(w))
    pal.frombytes(idx)
    trns = bytes(range(0, 256, 13))
    pal.save("pillow_palette.png", transparency=trns)
    out = bytearray()
    for i in idx:
        out += bytes(palette[i * 3:i * 3 + 3]) + bytes([trns[i] if i < len(trns) else 255])
    open("pillow_palette.rgba", "wb").write(bytes(out))
    # Refused files.
    Image.new("I;16", (4, 4)).save("pillow_16bit.png")
    depth_fixtures()


main()
