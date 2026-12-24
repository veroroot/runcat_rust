"""Original running-puppy silhouette frames (62x44 px, template style, facing right)."""
# 사용: python3 scripts/gen_dog_frames.py assets/frames_dog   (Pillow · pycairo 필요)
# 앱 아이콘(scripts/gen_app_icon.py)도 이 그림을 쓴다.
import math
import os
import sys

import cairo
from PIL import Image, ImageFilter

W, H, S = 62, 44, 8
GAP = 1.35  # 귀 · 가까운 다리 둘레의 투명한 틈

# 각도는 도: 0 = 아래, + = 앞쪽(오른쪽).
# y 높이, pitch 몸 기울기, len 몸 길이, arch 등 굽힘, head 머리 위치, ear 귀 · tail 꼬리 각도
# fn/ff = 앞다리 가까운/먼 쪽, hn/hf = 뒷다리 가까운/먼 쪽: (윗다리, 아랫다리)
FRAMES = [
    # 0 뻗어 날기
    dict(y=-2.5, pitch=-3, len=.6, arch=0, head=(.6, 0), ear=62, tail=-50, fn=(64, 74), ff=(36, 46), hn=(-60, -72), hf=(-32, -48)),
    # 1 앞발 착지
    dict(y=-.5, pitch=5, len=.2, arch=.5, head=(.3, 1), ear=34, tail=-42, fn=(26, 12), ff=(-6, -30), hn=(-46, -80), hf=(-18, -62)),
    # 2 앞발로 지나가며 뒷다리 당기기
    dict(y=-.5, pitch=5, len=-1.2, arch=1.3, head=(-.3, 1), ear=10, tail=-30, fn=(-14, -26), ff=(-30, -58), hn=(2, -40), hf=(34, -4)),
    # 3 모아 날기
    dict(y=-1.8, pitch=0, len=-2.2, arch=2.2, head=(-.6, 0), ear=24, tail=-20, fn=(30, -62), ff=(22, -74), hn=(26, -14), hf=(-6, -36)),
    # 4 뒷발 착지
    dict(y=-.2, pitch=-6, len=-1.2, arch=1.3, head=(-.3, -.5), ear=42, tail=-30, fn=(54, -14), ff=(20, -44), hn=(24, 2), hf=(-18, -30)),
    # 5 뒷발로 차기
    dict(y=-1, pitch=-8, len=.2, arch=.2, head=(.3, -.5), ear=54, tail=-42, fn=(60, 24), ff=(30, -8), hn=(-30, -40), hf=(-4, -16)),
]


def direction(deg):
    a = math.radians(deg)
    return math.sin(a), math.cos(a)


def blob(c, pts):
    """(x, y, 반지름) 원들을 이은, 굵기가 변하는 획"""
    for i, (x, y, r) in enumerate(pts):
        c.new_path()
        c.arc(x, y, r, 0, 2 * math.pi)
        c.fill()
        if i == 0:
            continue
        px, py, pr = pts[i - 1]
        a, d = math.atan2(y - py, x - px), math.hypot(x - px, y - py)
        if d <= abs(pr - r):
            continue
        b = math.acos((pr - r) / d)
        c.new_path()
        c.move_to(px + pr * math.cos(a + b), py + pr * math.sin(a + b))
        c.line_to(x + r * math.cos(a + b), y + r * math.sin(a + b))
        c.line_to(x + r * math.cos(a - b), y + r * math.sin(a - b))
        c.line_to(px + pr * math.cos(a - b), py + pr * math.sin(a - b))
        c.fill()


def cut(c, pts, gap=GAP):
    c.set_operator(cairo.OPERATOR_CLEAR)
    blob(c, [(x, y, r + gap) for x, y, r in pts])
    c.set_operator(cairo.OPERATOR_OVER)


def curve(p0, p1, p2, r0, r1, n=14):
    pts = []
    for i in range(n + 1):
        t = i / n
        u = 1 - t
        pts.append((u * u * p0[0] + 2 * t * u * p1[0] + t * t * p2[0],
                    u * u * p0[1] + 2 * t * u * p1[1] + t * t * p2[1], r0 + (r1 - r0) * t))
    return pts


def leg(top, angles, width):
    (ux, uy), (lx, ly), (fx, fy) = direction(angles[0]), direction(angles[1]), direction(angles[1] + 62)
    knee = (top[0] + ux * 6.8, top[1] + uy * 6.8)
    paw = (knee[0] + lx * 6.6, knee[1] + ly * 6.6)
    return [(*top, width), (*knee, 2.5), (*paw, 2.1), (paw[0] + fx * 1.5, paw[1] + fy * 1.5, 2.05)]


def draw(c, f):
    c.set_source_rgba(0, 0, 0, 1)
    cx, cy, half, pitch = 26.6, 24.3 + f["y"], 9.5 + f["len"], math.radians(f["pitch"])
    dx, dy = half * math.cos(pitch), half * math.sin(pitch)
    rump, chest = (cx - dx, cy - dy), (cx + dx, cy + dy)
    hip, shoulder = (rump[0] + .3, rump[1] + 2.6), (chest[0] - .2, chest[1] + 3)

    # 먼 다리 → 가까운 다리 둘레를 비움
    blob(c, leg((hip[0] + 1.8, hip[1]), f["hf"], 4.3))
    blob(c, leg((shoulder[0] + 1.6, shoulder[1]), f["ff"], 3.5))
    near = [leg(hip, f["hn"], 4.3), leg(shoulder, f["fn"], 3.5)]
    for l in near:
        x, y, r = l[1]
        cut(c, [(x, y, r - .9)] + l[2:])

    # 꼬리
    tx, ty = rump[0] - 4.5, rump[1] - 3.5
    (ux, uy), (vx, vy) = direction(180 - f["tail"]), direction(230 - f["tail"])
    mid = (tx + ux * 5.8, ty + uy * 5.8)
    blob(c, curve((tx + 2, ty + 1.5), mid, (mid[0] + vx * 3.6, mid[1] + vy * 3.6), 2.5, 1.5))

    # 몸통, 가까운 다리
    top = ((rump[0] + chest[0]) / 2, (rump[1] + chest[1]) / 2 - 2 * f["arch"])
    blob(c, curve(rump, top, chest, 6.0, 6.9))
    for l in near:
        blob(c, l)

    # 목, 머리, 주둥이, 코
    hx, hy = chest[0] + 8 + f["head"][0], cy - 12 + f["head"][1] - f["y"] * .25
    blob(c, [(chest[0] + .5, chest[1] - 1.5, 6.4), (hx - 2.5, hy + 3, 6.2)])
    blob(c, [(hx, hy, 8.6)])
    blob(c, [(hx + 3, hy + 2.6, 5.6), (hx + 10.2, hy + 3.4, 3.7)])
    blob(c, [(hx + 12.4, hy + .9, 1.9), (hx + 13, hy + .9, 1.7)])

    # 처진 귀 (빨리 달리면 뒤로 날린다)
    ex, ey = hx - 3.8, hy - 4.9
    (ux, uy), (vx, vy) = direction(-f["ear"] * .75 - 4), direction(-f["ear"] - 6)
    m = (ex + ux * 6, ey + uy * 6)
    ear = curve((ex, ey), m, (m[0] + vx * 6.2, m[1] + vy * 6.2), 2.6, 3.7)
    cut(c, ear, GAP + .1)
    blob(c, ear)
    blob(c, [(ex + .3, ey - .1, 2.7), (ex + 3.8, ey - .9, 2.8)])

    # 눈 (투명하게 뚫기)
    cut(c, [(hx + 3.6, hy - 1.1, 1.75)], 0)


def mask(f, size, scale, offset=(0, 0)):
    """size 크기 캔버스에 scale 배로 그린 모양 (알파). 흐린 뒤 다시 또렷하게 해서 이음매를 둥글게 한다."""
    surface = cairo.ImageSurface(cairo.FORMAT_ARGB32, *size)
    c = cairo.Context(surface)
    c.translate(*offset)
    c.scale(scale, scale)
    draw(c, f)
    surface.flush()
    im = Image.frombuffer("RGBa", size, bytes(surface.get_data()), "raw", "BGRa", surface.get_stride(), 1)
    k = max(6, .75 * scale)
    return im.convert("RGBA").getchannel("A").filter(ImageFilter.GaussianBlur(.62 * scale)).point(
        lambda v: max(0, min(255, int((v - 128) * k + 128))))


def frame(f):
    alpha = mask(f, (W * S, H * S), S).resize((W, H), Image.LANCZOS)
    im = Image.new("RGBA", (W, H), (40, 40, 40, 0))
    im.putalpha(alpha)
    return im


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for i, f in enumerate(FRAMES):
        frame(f).save(os.path.join(out, f"frame_{i}.png"), optimize=True)
