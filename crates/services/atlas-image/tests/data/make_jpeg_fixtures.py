"""Regenerates the JPEG fixtures of atlas-image: `python make_jpeg_fixtures.py` in this folder (plain python: Pillow lives in the user site, which -I hides).

red_8x8.jpg              an 8 by 8 pure red baseline JPEG (4:4:4), quality 95.
gradient_420.jpg/.rgba   a 24 by 16 colour gradient, baseline, 4:2:0 chroma, quality 90,
                         and the RGBA pixels Pillow (libjpeg) decodes it to.
gradient_prog.jpg/.rgba  the same picture as a progressive JPEG.
grey.jpg/.rgba           a 16 by 8 grey ramp, one channel.
"""
from PIL import Image


def gradient(width, height):
    image = Image.new("RGB", (width, height))
    for y in range(height):
        for x in range(width):
            image.putpixel((x, y), (x * 255 // (width - 1), y * 255 // (height - 1), 128))
    return image


def save(image, name, **options):
    image.save(name + ".jpg", "JPEG", **options)
    decoded = Image.open(name + ".jpg").convert("RGBA")
    with open(name + ".rgba", "wb") as out:
        out.write(decoded.tobytes())


Image.new("RGB", (8, 8), (255, 0, 0)).save("red_8x8.jpg", "JPEG", quality=95, subsampling=0)
save(gradient(24, 16), "gradient_420", quality=90, subsampling=2)
save(gradient(24, 16), "gradient_prog", quality=90, subsampling=2, progressive=True)
grey = Image.new("L", (16, 8))
for x in range(16):
    for y in range(8):
        grey.putpixel((x, y), x * 17)
save(grey, "grey", quality=90)
