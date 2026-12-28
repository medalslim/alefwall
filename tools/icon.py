"""Makes the program's icon and the small mark from the logo's own lines. Needs Pillow.

Each size is drawn on its own, 16 times larger, and then made smaller once."""
import io, pathlib, re, struct
from PIL import Image, ImageDraw

NORMAL = "M185 166L395 166L841 858L631 858ZM700 367L602 367L602 166L833 166L833 469L734.7 627.9L667.5 523.7L700 471ZM326 657L424 657L424 858L193 858L193 555L291.3 396.1L358.5 500.3L326 553Z"
SMALL = "M185 166L395 166L841 858L631 858ZM700 367L602 367L602 166L833 166L833 469L752.3 599.4L685.1 495.1L700 471ZM326 657L424 657L424 858L193 858L193 555L273.7 424.6L340.9 528.9L326 553Z"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
root = pathlib.Path(__file__).resolve().parent.parent


def shapes(path):
    for part in path.split("Z")[:-1]:
        yield [tuple(map(float, p.split())) for p in re.split("[ML]", part)[1:]]


def draw(size):
    small = size <= 32
    corner, path = (180, SMALL) if small else (224, NORMAL)
    left, top, scale = (165.99, 147, 1.0549) if small else (227.61, 212, 0.8671)
    big = size * 16
    k = big / 1024
    ground = Image.new("L", (big, big))
    ImageDraw.Draw(ground).rounded_rectangle((0, 0, big - 1, big - 1), corner * k, fill=255)
    mark = Image.new("L", (big, big))
    for shape in shapes(path):
        points = [((left + (x - 185) * scale) * k, (top + (y - 166) * scale) * k) for x, y in shape]
        ImageDraw.Draw(mark).polygon(points, fill=255)
    alpha, mark = (m.resize((size, size), Image.BOX) for m in (ground, mark))
    grey = mark.point(lambda v: round(11 + (255 - 11) * v / 255))
    return Image.merge("RGBA", (grey, grey, grey, alpha))


def plain(size, colour):
    """Only the mark, in one colour that says how Alefwall is doing."""
    big = size * 16
    scale = big * 0.94 / 692
    left, top = (big - 656 * scale) / 2, (big - 692 * scale) / 2
    mark = Image.new("L", (big, big))
    for shape in shapes(SMALL):
        ImageDraw.Draw(mark).polygon([(left + (x - 185) * scale, top + (y - 166) * scale) for x, y in shape], fill=255)
    image = Image.new("RGBA", (size, size), colour)
    image.putalpha(mark.resize((size, size), Image.BOX))
    return image


def ico(images):
    parts = []
    for image in images:
        png = io.BytesIO()
        image.save(png, "PNG", optimize=True)
        parts.append(png.getvalue())
        if image.width < 256:  # Older parts of Windows want small ones as plain pixels.
            n = image.width
            flipped = image.transpose(Image.FLIP_TOP_BOTTOM)
            mask = bytes((n + 31) // 32 * 4 * n)
            head = struct.pack("<IiiHHIIiiII", 40, n, n * 2, 1, 32, 0, 0, 0, 0, 0, 0)
            parts[-1] = head + flipped.tobytes("raw", "BGRA") + mask
    out, at = struct.pack("<HHH", 0, 1, len(images)), 6 + 16 * len(images)
    for image, part in zip(images, parts):
        side = image.width % 256
        out += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(part), at)
        at += len(part)
    return out + b"".join(parts)


data = ico([draw(size) for size in SIZES])
(root / "crates/app/ui/icon.ico").write_bytes(data)
(root / "assets/icon.ico").write_bytes(data)
# For a dark taskbar, and for a light one.
STATES = {"off-dark": "#85858A", "off-light": "#7C7C82", "problem-dark": "#FF6B61", "problem-light": "#D13438",
          "on-dark": "#3ECF8E", "on-light": "#0F8A50", "paused-dark": "#F2B63C", "paused-light": "#B56A00"}
for name, colour in STATES.items():
    images = [plain(size, colour) for size in (16, 20, 24, 28, 32, 36, 40, 48, 64)]
    (root / f"crates/tray/icons/{name}.ico").write_bytes(ico(images))
draw(32).save(root / "crates/app/ui/icon.png", optimize=True)
view = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="185 166 656 692" fill="#fff"><path d="%s"/></svg>\n'
(root / "crates/app/ui/mark.svg").write_text(view % NORMAL, newline="\n")
(root / "crates/app/ui/mark-small.svg").write_text(view % SMALL, newline="\n")
(root / "assets/logo.svg").write_text(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024"><rect width="1024" height="1024" rx="224" fill="#0b0b0b"/>'
    '<path fill="#fff" transform="translate(227.61 212) scale(0.8671) translate(-185 -166)" d="%s"/></svg>\n' % NORMAL, newline="\n")
