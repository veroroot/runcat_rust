"""Original paw-print runner frames (44x44 px, template style): the paw pats left and right."""
# 사용: python3 scripts/gen_paw_frames.py assets/frames_paw   (Pillow 필요)
import math
import os
import sys

from PIL import Image, ImageDraw, ImageFilter

W, H, S = 44, 44, 8

# tilt 기울기(도, + = 오른쪽), y 높이, squash 눌림(납작해지는 정도), spread 발가락 벌어짐
FRAMES = [
    dict(tilt=0, y=1.2, squash=.07, spread=1.08),   # 딛기
    dict(tilt=9, y=-.6, squash=0, spread=1.0),
    dict(tilt=16, y=-1.6, squash=-.04, spread=.94),  # 오른쪽으로 들기
    dict(tilt=0, y=1.2, squash=.07, spread=1.08),   # 딛기
    dict(tilt=-9, y=-.6, squash=0, spread=1.0),
    dict(tilt=-16, y=-1.6, squash=-.04, spread=.94),  # 왼쪽으로 들기
]

# (중심 x, y, 반지름 x, y, 기울기) — 발바닥 가운데가 원점
PAD = [(0, 5.2, 7.6, 6.2, 0), (-4.9, 9.2, 4.9, 4.1, -20), (4.9, 9.2, 4.9, 4.1, 20), (0, 9.0, 5.0, 3.7, 0)]
TOES = [(-12.2, -1.0, 3.5, 4.8, -20), (-4.8, -8.4, 3.8, 5.4, -6), (4.8, -8.4, 3.8, 5.4, 6), (12.2, -1.0, 3.5, 4.8, 20)]


def frame(f):
    im = Image.new("L", (W * S, H * S), 0)
    d = ImageDraw.Draw(im)
    tilt = math.radians(f["tilt"])

    def ellipse(cx, cy, rx, ry, deg):
        a, pts = math.radians(deg), []
        for i in range(72):
            t = 2 * math.pi * i / 72
            ex, ey = rx * math.cos(t), ry * math.sin(t)
            x = (cx + ex * math.cos(a) - ey * math.sin(a)) * (1 + f["squash"])
            y = (cy + ex * math.sin(a) + ey * math.cos(a)) * (1 - f["squash"])
            pts.append(((W / 2 + x * math.cos(tilt) - y * math.sin(tilt)) * S,
                        (H / 2 - .4 + f["y"] + x * math.sin(tilt) + y * math.cos(tilt)) * S))
        d.polygon(pts, fill=255)

    for e in PAD:
        ellipse(*e)
    for x, y, rx, ry, deg in TOES:
        ellipse(x * f["spread"], y * f["spread"], rx, ry, deg)

    # 이음매를 둥글게: 흐린 뒤 다시 또렷하게
    alpha = im.filter(ImageFilter.GaussianBlur(.6 * S)).point(lambda v: max(0, min(255, (v - 128) * 6 + 128)))
    out = Image.new("RGBA", (W, H), (40, 40, 40, 0))
    out.putalpha(alpha.resize((W, H), Image.LANCZOS))
    return out


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for i, f in enumerate(FRAMES):
        frame(f).save(os.path.join(out, f"frame_{i}.png"), optimize=True)
