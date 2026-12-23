#!/usr/bin/env python3
"""NoPilot logo: Keycap Buddy. A smiling keycap between the two edge
sliders (amber brightness, blue volume) on a dark tile.
Geometry reviewed at 256/32/16; 16px is hand-snapped, not downscaled.
Regenerates logo.png (512) and nopilot.ico (16..256). Needs Pillow.
"""
from PIL import Image, ImageDraw

BG = (32, 32, 32, 255)
TRACK = (107, 107, 107, 255)
AMBER = (255, 194, 71, 255)
BLUE = (96, 205, 255, 255)
KEY = (245, 245, 245, 255)
KEY_SIDE = (175, 175, 175, 255)
INK = (32, 32, 32, 255)


def master(size=1024):
    """Draw on a 256 grid scaled up, downsampled by caller."""
    k = size / 256
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)

    def rr(box, r, fill):
        d.rounded_rectangle([c * k for c in box], radius=r * k, fill=fill)

    rr([8, 8, 248, 248], 52, BG)
    # slider tracks + fills (unequal heights read as adjustable)
    rr([24, 64, 48, 192], 12, TRACK)
    rr([24, 96, 48, 192], 12, AMBER)
    rr([208, 64, 232, 192], 12, TRACK)
    rr([208, 144, 232, 192], 12, BLUE)
    # keycap side then face
    rr([72, 80, 184, 192], 24, KEY_SIDE)
    rr([72, 64, 184, 176], 24, KEY)
    # eyes
    rr([96, 96, 112, 128], 8, INK)
    rr([144, 96, 160, 128], 8, INK)
    # smile: quadratic-ish arc, small
    d.arc([108 * k, 128 * k, 148 * k, 164 * k], start=25, end=155,
          fill=INK, width=max(2, int(8 * k)))
    return img


def small16():
    img = Image.new("RGBA", (16, 16), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([0, 0, 15, 15], radius=3, fill=BG)
    d.rectangle([1, 5, 2, 11], fill=AMBER)
    d.rectangle([13, 9, 14, 11], fill=BLUE)
    d.rectangle([4, 11, 11, 11], fill=KEY_SIDE)
    d.rounded_rectangle([4, 3, 11, 10], radius=1, fill=KEY)
    d.rectangle([6, 6, 6, 7], fill=INK)
    d.rectangle([9, 6, 9, 7], fill=INK)
    return img


def main():
    big = master(1024)
    big.resize((512, 512), Image.LANCZOS).save("assets/logo.png")
    sizes = [256, 128, 64, 48, 32, 24, 20]
    icons = [big.resize((s, s), Image.LANCZOS) for s in sizes]
    icons.append(small16())
    icons[0].save("assets/nopilot.ico", format="ICO",
                  sizes=[(s, s) for s in sizes + [16]],
                  append_images=icons[1:])
    print("wrote assets/logo.png assets/nopilot.ico")


if __name__ == "__main__":
    main()
