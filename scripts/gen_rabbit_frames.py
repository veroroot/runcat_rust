"""Original hopping-rabbit silhouette frames (74x44 px, template style, facing right)."""
# 사용: python3 scripts/gen_rabbit_frames.py assets/frames_rabbit   (Pillow 필요)
import math, os, sys
from PIL import Image, ImageDraw

W, H, S = 74, 44, 8
INK = (40, 40, 40, 255)

# bob: 몸 높이, tilt: 몸 기울기(도, +는 앞이 아래), ear: 귀 각도(뒤로 눕는 정도)
# hind: (무릎, 발끝), front: (팔꿈치, 앞발)
FRAMES = [
    # 0: 웅크림
    dict(bob=4, tilt=0, ear=10, hind=((24, 37), (32, 40)), front=((44, 36), (47, 40))),
    # 1: 박차기 (뒷다리 뒤로 쭉, 앞다리 앞으로)
    dict(bob=0, tilt=-12, ear=35, hind=((18, 34), (8, 38)), front=((50, 28), (56, 30))),
    # 2: 공중 (몸을 길게)
    dict(bob=-5, tilt=0, ear=45, hind=((16, 27), (8, 30)), front=((52, 25), (60, 26))),
    # 3: 앞발 착지
    dict(bob=-1, tilt=12, ear=30, hind=((20, 25), (14, 22)), front=((50, 34), (54, 40))),
    # 4: 뒷발 모으기
    dict(bob=2, tilt=6, ear=20, hind=((26, 34), (36, 38)), front=((46, 35), (48, 40))),
]


def frame(f):
    im = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    b = f["bob"]
    cx, cy = 34, 24 + b
    t = math.radians(f["tilt"])

    def rot(x, y):
        # 몸 중심 기준 기울이기
        dx, dy = x - cx, y - cy
        return (cx + dx * math.cos(t) - dy * math.sin(t), cy + dx * math.sin(t) + dy * math.cos(t))

    def P(x, y):
        return (x * S, y * S)

    def dot(x, y, r):
        d.ellipse([(x - r) * S, (y - r) * S, (x + r) * S, (y + r) * S], fill=INK)

    def limb(top, knee, paw, w):
        pts = [P(*top), P(*knee), P(*paw)]
        d.line(pts, fill=INK, width=int(w * S), joint="curve")
        for p in (top, knee, paw):
            dot(p[0], p[1], w / 2)

    # 꼬리 (동그란 솜뭉치)
    dot(*rot(19, 20 + b), 3.2)
    # 몸통 (뒤가 통통한 달걀형): 여러 원을 겹쳐 만든다
    # 기울어진 타원 (몸 앞쪽) + 둥근 엉덩이
    pts = [rot(34 + 12 * math.cos(k * math.pi / 24), 23 + b + 6.5 * math.sin(k * math.pi / 24)) for k in range(48)]
    d.polygon([P(*q) for q in pts], fill=INK)
    dot(*rot(25, 24 + b), 7.5)
    # 뒷다리 (크고 굵게)
    hip = rot(25, 27 + b)
    limb(hip, f["hind"][0], f["hind"][1], 4.4)
    dot(f["hind"][1][0] + 1.5, f["hind"][1][1], 2.4)  # 긴 발
    # 앞다리 (가늘게)
    sh = rot(45, 26 + b)
    limb(sh, f["front"][0], f["front"][1], 2.6)
    # 머리
    hx, hy = rot(50, 17 + b)
    dot(hx, hy, 5.6)
    dot(hx + 4.2, hy + 1.6, 3.2)  # 주둥이
    # 귀 두 개 (길게, 뒤로 눕는다)
    for off, extra in ((0.0, 0), (-2.2, 8)):
        a = math.radians(-100 - f["ear"] - extra)
        bx, by = hx - 1.5 + off, hy - 3.5
        L = 12
        tx, ty = bx + math.cos(a) * L, by + math.sin(a) * L
        nx, ny = -math.sin(a), math.cos(a)
        d.polygon([P(bx - nx * 2.0, by - ny * 2.0), P(bx + nx * 2.0, by + ny * 2.0),
                   P(tx + nx * 1.6, ty + ny * 1.6), P(tx - nx * 1.6, ty - ny * 1.6)], fill=INK)
        dot(tx, ty, 1.7)
    # 눈 (투명)
    ex, ey, r = hx + 1.8, hy - 1.2, 1.2
    d.ellipse([(ex - r) * S, (ey - r) * S, (ex + r) * S, (ey + r) * S], fill=(0, 0, 0, 0))
    return im.resize((W, H), Image.LANCZOS)


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for i, f in enumerate(FRAMES):
        frame(f).save(os.path.join(out, f"frame_{i}.png"), optimize=True)
