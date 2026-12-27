"""Writes the codec fixtures of atlas-audio into tests/data (run: python -I make_codec_fixtures.py).

The sources are synthetic signals computed here (no recorded sound, so no licence question). They
are encoded and decoded by FFmpeg, an independent implementation, which is the oracle of the own
decoders:

- IMA ADPCM WAV: encoded by FFmpeg's `adpcm_ima_wav` encoder; the `.s16` file next to it is
  FFmpeg's own decode (signed 16-bit little-endian, interleaved), which the own decoder must match.
- Ogg Vorbis: encoded by FFmpeg with libvorbis (`-c:a libvorbis`), bit-exact flags so the bytes do
  not carry a version string. The own decoder is compared with `lewton` (the test oracle) in the
  tests.
- QOA: the `.qoa` fixtures are written by the own encoder (the test `qoa_fixture_is_what_the_
  encoder_writes` with ATLAS_WRITE_FIXTURES=1); this script then stores FFmpeg's decode of each as
  `.s16`, the vector the own decoder must match bit for bit.

Recorded with FFmpeg 9.0.2 (gyan.dev full build, libvorbis enabled), 2026-11-29.
"""

import math
import os
import struct
import subprocess
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "data")
QOA = os.path.join(HERE, "fixtures", "formats", "qoa", "v1")


def lcg(seed):
    """A small deterministic noise source in [-1, 1)."""
    state = seed
    while True:
        state = (state * 1103515245 + 12345) & 0x7FFFFFFF
        yield state / 0x40000000 - 1.0


def wav16(path, rate, channels, frames):
    """Writes interleaved float frames in [-1, 1] as 16-bit PCM."""
    data = b"".join(
        struct.pack("<h", max(-32768, min(32767, int(round(s * 32767))))) for s in frames
    )
    fmt = struct.pack("<HHIIHH", 1, channels, rate, rate * channels * 2, channels * 2, 16)
    body = b"WAVE" + b"fmt " + struct.pack("<I", len(fmt)) + fmt
    body += b"data" + struct.pack("<I", len(data)) + data
    with open(path, "wb") as f:
        f.write(b"RIFF" + struct.pack("<I", len(body)) + body)


def ffmpeg(*args):
    subprocess.run(["ffmpeg", "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def sweep_mono(rate, seconds):
    """A sweep from 200 to 4000 Hz with two clicks (they make the encoder switch to short blocks)."""
    out = []
    n = int(rate * seconds)
    phase = 0.0
    for i in range(n):
        f = 200 + 3800 * i / n
        phase += 2 * math.pi * f / rate
        s = 0.4 * math.sin(phase)
        for at in (0.2, 0.4):
            k = i - int(at * rate)
            if 0 <= k < 64:
                s += 0.5 * (1 - k / 64) * (1 if k % 2 == 0 else -1)
        out.append(s)
    return out


def chord_stereo(rate, seconds):
    """Two tones, one per side, and a burst of noise on both in the middle."""
    noise = lcg(7)
    out = []
    n = int(rate * seconds)
    for i in range(n):
        t = i / rate
        burst = 0.3 * next(noise) if int(0.24 * rate) <= i < int(0.26 * rate) else 0.0
        out.append(0.3 * math.sin(2 * math.pi * 330 * t) + burst)
        out.append(0.3 * math.sin(2 * math.pi * 523.25 * t) + 0.1 * math.sin(2 * math.pi * 3000 * t) + burst)
    return out


def tone(rate, seconds, f):
    return [0.5 * math.sin(2 * math.pi * f * i / rate) for i in range(int(rate * seconds))]


def main():
    os.makedirs(DATA, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "src.wav")
        # IMA ADPCM, mono 16000 Hz and stereo 22050 Hz.
        wav16(src, 16000, 1, tone(16000, 0.25, 440))
        ffmpeg("-i", src, "-c:a", "adpcm_ima_wav", os.path.join(DATA, "tone_ima_adpcm_mono.wav"))
        wav16(src, 22050, 2, chord_stereo(22050, 0.2))
        ffmpeg("-i", src, "-c:a", "adpcm_ima_wav", os.path.join(DATA, "chord_ima_adpcm_stereo.wav"))
        for name in ("tone_ima_adpcm_mono", "chord_ima_adpcm_stereo"):
            ffmpeg("-i", os.path.join(DATA, name + ".wav"), "-f", "s16le", os.path.join(DATA, name + ".s16"))
        # Ogg Vorbis, mono 22050 Hz with short blocks, and stereo 44100 Hz.
        bitexact = ["-fflags", "+bitexact", "-flags:a", "+bitexact", "-map_metadata", "-1"]
        wav16(src, 22050, 1, sweep_mono(22050, 0.6))
        ffmpeg("-i", src, "-c:a", "libvorbis", "-q:a", "3", *bitexact, os.path.join(DATA, "sweep_mono.ogg"))
        wav16(src, 44100, 2, chord_stereo(44100, 0.5))
        ffmpeg("-i", src, "-c:a", "libvorbis", "-q:a", "4", *bitexact, os.path.join(DATA, "chord_stereo.ogg"))
    # QOA: FFmpeg's decode of the own encoder's files.
    if os.path.isdir(QOA):
        for file in sorted(os.listdir(QOA)):
            if file.endswith(".qoa"):
                stem = file[:-4]
                ffmpeg("-i", os.path.join(QOA, file), "-f", "s16le", os.path.join(DATA, stem + "_qoa.s16"))


if __name__ == "__main__":
    main()
