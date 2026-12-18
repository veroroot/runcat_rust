"""Original running-dog silhouette frames (74x44 px, template style, facing right)."""
# 사용: python3 scripts/gen_dog_frames.py assets/frames_dog   (Pillow 필요)
import math, sys
from PIL import Image, ImageDraw

W, H, S = 74, 44, 8
OUT = sys.argv[1]
INK = (40, 40, 40, 255)

# (bob, ear_angle, tail_angle, front legs [(knee, paw) near, far], hind legs [...])
FRAMES = [
    # 0: 뻗기 (앞다리 앞으로, 뒷다리 뒤로)
    dict(bob=-2, ear=35, tail=-30,
         front=[((51, 31), (58, 36)), ((49, 32), (55, 38))],
         hind=[((17, 31), (9, 34)), ((19, 32), (12, 37))]),
    # 1: 착지
    dict(bob=0, ear=15, tail=-15,
         front=[((49, 33), (50, 40)), ((46, 33), (45, 40))],
         hind=[((19, 33), (15, 40)), ((21, 33), (19, 40))]),
    # 2: 모으기 (다리가 몸 아래에서 교차)
    dict(bob=1, ear=0, tail=0,
         front=[((44, 33), (39, 39)), ((42, 33), (36, 38))],
         hind=[((26, 33), (31, 39)), ((24, 33), (28, 39))]),
    # 3: 차기
    dict(bob=0, ear=10, tail=-20,
         front=[((50, 32), (54, 39)), ((48, 33), (50, 40))],
         hind=[((18, 33), (12, 39)), ((20, 34), (16, 40))]),
    # 4: 공중 (다리 접기)
    dict(bob=-2, ear=40, tail=-40,
         front=[((50, 31), (47, 35)), ((48, 32), (45, 36))],
         hind=[((19, 31), (22, 35)), ((21, 32), (25, 36))]),
]


def P(x, y):
    return (x * S, y * S)


def frame(f):
    im = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    b = f["bob"]

    def leg(top, knee, paw, w=3.2):
        pts = [P(*top), P(knee[0], knee[1] + b), P(paw[0], paw[1] + b * 0.3)]
        d.line(pts, fill=INK, width=int(w * S), joint="curve")
        for x, y in pts:
            r = w * S / 2
            d.ellipse([x - r, y - r, x + r, y + r], fill=INK)

    # 뒤쪽(먼) 다리 먼저
    leg((22, 27 + b), *f["hind"][1])
    leg((44, 27 + b), *f["front"][1])

    # 꼬리: 엉덩이에서 위로 굽은 선
    a = math.radians(-120 + f["tail"])
    base = (19, 22 + b)
    mid = (base[0] + math.cos(a) * 5, base[1] + math.sin(a) * 5)
    a2 = a + math.radians(-25)
    tip = (mid[0] + math.cos(a2) * 5, mid[1] + math.sin(a2) * 5)
    d.line([P(*base), P(*mid), P(*tip)], fill=INK, width=int(2.6 * S), joint="curve")
    r = 1.3 * S
    d.ellipse([P(*tip)[0] - r, P(*tip)[1] - r, P(*tip)[0] + r, P(*tip)[1] + r], fill=INK)

    # 몸통 (길쭉한 타원) + 가슴
    d.ellipse([P(18, 19 + b), P(48, 31 + b)], fill=INK)
    d.ellipse([P(38, 17 + b), P(50, 30 + b)], fill=INK)
    # 목
    d.polygon([P(42, 20 + b), P(50, 11 + b), P(56, 15 + b), P(49, 25 + b)], fill=INK)
    # 머리
    d.ellipse([P(48, 6 + b), P(60, 18 + b)], fill=INK)
    # 주둥이 (네모나게 앞으로)
    d.rounded_rectangle([P(55, 11 + b), P(66, 17.5 + b)], radius=2.5 * S, fill=INK)
    # 코
    d.ellipse([P(64, 10.5 + b), P(68, 14 + b)], fill=INK)

    # 처진 귀 (머리 뒤쪽에서 아래로, 달리면 뒤로 펄럭)
    ea = math.radians(100 + f["ear"])
    ex, ey = 51, 8 + b
    tipx, tipy = ex + math.cos(ea) * 8, ey + math.sin(ea) * 8
    nx, ny = -math.sin(ea), math.cos(ea)
    d.polygon([P(ex - nx * 2.2, ey - ny * 2.2), P(ex + nx * 2.2, ey + ny * 2.2),
               P(tipx + nx * 1.6, tipy + ny * 1.6), P(tipx - nx * 1.6, tipy - ny * 1.6)], fill=INK)
    r = 1.8 * S
    d.ellipse([P(tipx, tipy)[0] - r, P(tipx, tipy)[1] - r, P(tipx, tipy)[0] + r, P(tipx, tipy)[1] + r], fill=INK)

    # 앞쪽(가까운) 다리
    leg((24, 27 + b), *f["hind"][0], w=3.6)
    leg((45, 26 + b), *f["front"][0], w=3.6)

    # 눈 (투명하게 뚫기)
    cx, cy, r = 56.5 * S, (10.5 + b) * S, 1.3 * S
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(0, 0, 0, 0))
    return im.resize((W, H), Image.LANCZOS)


if __name__ == "__main__":
    import os
    os.makedirs(OUT, exist_ok=True)
    for i, f in enumerate(FRAMES):
        frame(f).save(os.path.join(OUT, f"frame_{i}.png"), optimize=True)
