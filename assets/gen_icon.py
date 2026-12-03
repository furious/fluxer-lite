"""Generates the application icons in assets/icons. Needs Pillow and the Arial font."""
import pathlib
from PIL import Image, ImageDraw, ImageFont

SCALE = 8
BLUE, RED = "#4f55d6", "#e5484d"


def badge(d, n, box, text):
    """Red circle with the number, in fractions of side `n`."""
    x0, y0, x1, y1 = (v * n for v in box)
    d.ellipse((x0, y0, x1, y1), fill=RED)
    font = ImageFont.truetype("arialbd.ttf", round((y1 - y0) * (0.82 if len(text) == 1 else 0.62)))
    d.text(((x0 + x1) / 2, (y0 + y1) / 2), text, font=font, fill="white", anchor="mm")


def app(size, text=None):
    n = size * SCALE
    img = Image.new("RGBA", (n, n))
    d = ImageDraw.Draw(img)
    at = lambda *v: [round(x * n) for x in v]
    d.rounded_rectangle(at(0.02, 0.02, 0.98, 0.98), round(0.24 * n), fill=BLUE)
    d.rounded_rectangle(at(0.2, 0.24, 0.8, 0.67), round(0.14 * n), fill="white")
    d.polygon(at(0.3, 0.6, 0.52, 0.6, 0.3, 0.84), fill="white")
    # At small sizes the dots would turn into a blur.
    if size >= 32:
        for x in (0.35, 0.5, 0.65):
            d.ellipse(at(x - 0.045, 0.41, x + 0.045, 0.5), fill=BLUE)
    if text:
        d.ellipse(at(0.26, 0.26, 1.04, 1.04), fill=(0, 0, 0, 0))
        badge(d, n, (0.31, 0.31, 1, 1), text)
    return img.resize((size, size), Image.LANCZOS)


def overlay(size, text):
    n = size * SCALE
    img = Image.new("RGBA", (n, n))
    badge(ImageDraw.Draw(img), n, (0, 0, 1, 1), text)
    return img.resize((size, size), Image.LANCZOS)


root = pathlib.Path(__file__).resolve().parent / "icons"
root.mkdir(exist_ok=True)


def save(name, images):
    # BMP: the resource compiler and Windows 7 accept it at any size.
    images[-1].save(
        root / f"{name}.ico",
        sizes=[i.size for i in images],
        append_images=images[:-1],
        bitmap_format="bmp",
    )


# The file number is the resource number in the executable (see src/tray.rs).
save("1", [app(s) for s in (16, 20, 24, 32, 40, 48, 64)])
for count in range(1, 11):
    text = str(count) if count < 10 else "9+"
    save(str(10 + count), [app(s, text) for s in (16, 20, 24, 32)])
    save(str(30 + count), [overlay(s, text) for s in (16, 20, 24, 32)])
