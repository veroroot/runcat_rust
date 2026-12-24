"""App icon: the running puppy on an orange tile (AppIcon.icns, AppIcon.ico)."""
# 사용: python3 scripts/gen_app_icon.py assets   (Pillow · pycairo 필요)
import os
import sys

from PIL import Image, ImageDraw

from gen_dog_frames import FRAMES, mask

N = 1024
TOP, BOTTOM = (255, 176, 84), (240, 120, 48)


def icon(dog_scale, margin):
    """margin: 타일 바깥 여백 (macOS 아이콘 규격은 1024 중 100)"""
    span = N - 2 * margin
    tile = Image.new("RGB", (1, N))
    for y in range(N):
        t = max(0, min(1, (y - margin) / span))
        tile.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM)))
    tile = tile.resize((N, N))
    big = (N * 2, N * 2)
    s = dog_scale * 2
    dog = mask(FRAMES[0], big, s, (N - 31 * s, N - 20.4 * s)).resize((N, N), Image.LANCZOS)
    tile.paste((255, 255, 255), (0, 0), dog)
    shape = Image.new("L", big, 0)
    box = [margin * 2, margin * 2, (N - margin) * 2 - 1, (N - margin) * 2 - 1]
    ImageDraw.Draw(shape).rounded_rectangle(box, radius=span * .225 * 2, fill=255)
    tile.putalpha(shape.resize((N, N), Image.LANCZOS))
    return tile


if __name__ == "__main__":
    out = sys.argv[1]
    icon(11.8, 100).save(os.path.join(out, "AppIcon.icns"))
    # Windows 는 여백 없이 꽉 채워야 작은 크기에서도 보인다.
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    icon(14.6, 16).save(os.path.join(out, "AppIcon.ico"), sizes=[(s, s) for s in sizes])
