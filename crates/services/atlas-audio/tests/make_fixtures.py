"""Writes the WAV fixtures of atlas-audio into tests/data (run: python -I make_fixtures.py).

Every file is small and deterministic, so the bytes in the repository are what this script
writes. The tests check exact sample values, so the values below are the reference.
"""

import math
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")

# The subformat GUID tail of WAVE_FORMAT_EXTENSIBLE (KSDATAFORMAT_SUBTYPE_*).
GUID_TAIL = bytes([0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71])


def chunk(cid, body):
    pad = b"\x00" if len(body) % 2 else b""
    return cid + struct.pack("<I", len(body)) + body + pad


def riff(chunks):
    body = b"WAVE" + b"".join(chunks)
    return b"RIFF" + struct.pack("<I", len(body)) + body


def fmt_plain(tag, channels, rate, bits):
    align = channels * bits // 8
    return chunk(b"fmt ", struct.pack("<HHIIHH", tag, channels, rate, rate * align, align, bits))


def fmt_extensible(sub, channels, rate, bits):
    align = channels * bits // 8
    body = struct.pack("<HHIIHH", 0xFFFE, channels, rate, rate * align, align, bits)
    body += struct.pack("<HHI", 22, bits, 0x3 if channels == 2 else 0x4)
    body += struct.pack("<H", sub) + GUID_TAIL
    return chunk(b"fmt ", body)


def pcm16(values):
    return b"".join(struct.pack("<h", v) for v in values)


def f32(values):
    return b"".join(struct.pack("<f", v) for v in values)


def write(name, data):
    with open(os.path.join(DATA, name), "wb") as f:
        f.write(data)


def main():
    os.makedirs(DATA, exist_ok=True)
    # 16-bit PCM stereo, 8000 Hz, with an odd-sized LIST chunk before the data (it must be
    # skipped with its pad byte). Frames: (0, 16384) (-32768, 32767) (-1, 1).
    write(
        "pcm16_stereo.wav",
        riff([
            fmt_plain(1, 2, 8000, 16),
            chunk(b"LIST", b"INFOabc"),
            chunk(b"data", pcm16([0, 16384, -32768, 32767, -1, 1])),
        ]),
    )
    # 32-bit float mono, 11025 Hz, as WAVE_FORMAT_EXTENSIBLE with the IEEE float subformat.
    write(
        "f32_mono_extensible.wav",
        riff([
            fmt_extensible(3, 1, 11025, 32),
            chunk(b"data", f32([0.0, 0.5, -1.0, 0.25, 1.0])),
        ]),
    )
    # The scene of the offline render: a 440 Hz tone, 16-bit mono at 16000 Hz, 0.1 s.
    tone = [int(round(12000 * math.sin(2 * math.pi * 440 * n / 16000))) for n in range(1600)]
    write("tone_pcm16_mono.wav", riff([fmt_plain(1, 1, 16000, 16), chunk(b"data", pcm16(tone))]))
    # And music: two tones, float stereo at 22050 Hz (resampled to 16000), 0.05 s.
    music = []
    for n in range(1102):
        t = n / 22050
        music.append(0.25 * math.sin(2 * math.pi * 330 * t))
        music.append(0.25 * math.sin(2 * math.pi * 550 * t))
    write("chord_f32_stereo.wav", riff([fmt_plain(3, 2, 22050, 32), chunk(b"data", f32(music))]))
    # The other PCM widths (AU-P3). 8-bit is unsigned with 128 as silence.
    write(
        "pcm8_mono.wav",
        riff([fmt_plain(1, 1, 8000, 8), chunk(b"data", bytes([0, 128, 255, 1, 127]))]),
    )
    # 24-bit stereo, 44100 Hz. Frames: (0, 4194304) (-8388608, 8388607) (-1, 1).
    pcm24 = b"".join(struct.pack("<i", v)[:3] for v in [0, 4194304, -8388608, 8388607, -1, 1])
    write("pcm24_stereo.wav", riff([fmt_plain(1, 2, 44100, 24), chunk(b"data", pcm24)]))
    # 32-bit integer mono, 48000 Hz, as WAVE_FORMAT_EXTENSIBLE with the PCM subformat.
    pcm32 = b"".join(struct.pack("<i", v) for v in [0, 1073741824, -2147483648, 2147483647, -1])
    write("pcm32_mono_extensible.wav", riff([fmt_extensible(1, 1, 48000, 32), chunk(b"data", pcm32)]))


if __name__ == "__main__":
    main()
