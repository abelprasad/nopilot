#!/usr/bin/env python3
"""NoPilot logo: tools are the sliders. An amber wrench (brightness,
left edge) and a blue screwdriver (volume, right edge) stand upright
on a dark keycap tile. No separate slider bars: the tools keep the
slider colors and positions. Geometry from an Opus brainstorm plus a
separate Opus review (blunt prong tips, flat jaw floor, visible
keycap lip, main edges on multiples of 8 so 32px lands on whole
pixels); 16px is hand-snapped, not downscaled.
Regenerates logo.png (512) and nopilot.ico (16..256). Needs Pillow.
"""
from PIL import Image, ImageDraw

FACE = (32, 32, 32, 255)        # #202020 keycap face
LIP = (74, 74, 74, 255)         # #4A4A4A keycap lip, visible on dark
AMBER = (255, 183, 43, 255)     # #FFB72B wrench = brightness
BLUE = (61, 165, 255, 255)      # #3DA5FF handle = volume
GROOVE = (31, 111, 191, 255)    # #1F6FBF
STEEL = (244, 241, 234, 255)    # #F4F1EA blade/shaft/collar


def master(size=1024, detail=True):
    """Draw on a 256 grid scaled up, downsampled by caller.
    detail=False drops the hanging hole and handle grooves (<=32px).
    """
    k = size / 256
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    def rr(box, r, fill):
        d.rounded_rectangle([c * k for c in box], radius=r * k, fill=fill)

    def poly(points, fill):
        d.polygon([(x * k, y * k) for x, y in points], fill=fill)

    # Keycap tile: lip behind, face shifted up so the lip shows.
    rr([8, 8, 248, 248], 52, LIP)
    rr([8, 8, 248, 240], 52, FACE)
    # Wrench (left, amber): shaft, head, blunt prong tips, jaw cutout.
    rr([72, 80, 104, 216], 16, AMBER)
    d.ellipse([48 * k, 24 * k, 128 * k, 104 * k], fill=AMBER)
    d.rectangle([48 * k, 16 * k, 128 * k, 32 * k], fill=FACE)
    poly([(72, 16), (104, 16), (104, 60), (96, 68), (80, 68), (72, 60)], FACE)
    if detail:
        d.ellipse([81 * k, 193 * k, 95 * k, 207 * k], fill=FACE)
    # Screwdriver (right, blue): flathead blade, shaft, collar, handle.
    poly([(172, 32), (196, 32), (198, 56), (192, 72), (176, 72), (170, 56)], STEEL)
    d.rectangle([176 * k, 64 * k, 192 * k, 128 * k], fill=STEEL)
    rr([160, 128, 208, 216], 18, BLUE)
    rr([166, 118, 202, 136], 6, STEEL)
    if detail:
        rr([173, 148, 179, 196], 3, GROOVE)
        rr([189, 148, 195, 196], 3, GROOVE)
    return img


def small16():
    """Hand-snapped tray icon. The 2px jaw gap is what makes the
    amber shape a wrench; never narrow it."""
    img = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, 15, 15], radius=3, fill=FACE)
    # Wrench: prongs, head, neck, shaft.
    d.rectangle([2, 2, 3, 3], fill=AMBER)
    d.rectangle([6, 2, 7, 3], fill=AMBER)
    d.rectangle([2, 4, 7, 5], fill=AMBER)
    d.rectangle([3, 6, 6, 6], fill=AMBER)
    d.rectangle([4, 7, 5, 13], fill=AMBER)
    # Screwdriver: steel shaft, blue handle with rounded bottom corners.
    d.rectangle([11, 2, 12, 7], fill=STEEL)
    d.rectangle([10, 8, 13, 13], fill=BLUE)
    d.point([(10, 13), (13, 13)], fill=FACE)
    return img


def main():
    big = master(1024)
    big.resize((512, 512), Image.LANCZOS).save("assets/logo.png")
    sizes = [256, 128, 64, 48]
    icons = [big.resize((s, s), Image.LANCZOS) for s in sizes]
    # <=32px: no hole/grooves; 20/24 hand-checked via the same
    # simplified master so tray scaling stays crisp.
    simple = master(1024, detail=False)
    for s in [32, 24, 20]:
        icons.append(simple.resize((s, s), Image.LANCZOS))
    icons.append(small16())
    icons[0].save("assets/nopilot.ico", format="ICO",
                  sizes=[(s, s) for s in sizes + [32, 24, 20, 16]],
                  append_images=icons[1:])
    print("wrote assets/logo.png assets/nopilot.ico")


if __name__ == "__main__":
    main()
