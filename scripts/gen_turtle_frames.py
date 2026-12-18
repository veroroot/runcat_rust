"""Original walking-turtle silhouette frames (74x44 px, template style, facing right)."""
# 사용: python3 scripts/gen_turtle_frames.py assets/frames_turtle   (Pillow 필요)
import math, os, sys
from PIL import Image, ImageDraw

W, H, S = 74, 44, 8
INK = (40, 40, 40, 255)

# 다리 위상: 대각선 다리(앞-가까운 & 뒤-먼)가 함께 움직이는 느린 걸음
PHASES = [0.0, 0.2, 0.4, 0.6, 0.8]


def frame(phase):
    im = Image.new("RGBA", (W * S, H * S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)

    def P(x, y):
        return (x * S, y * S)

    def dot(x, y, r, fill=INK):
        d.ellipse([(x - r) * S, (y - r) * S, (x + r) * S, (y + r) * S], fill=fill)

    swing = math.sin(phase * 2 * math.pi)  # -1..1
    bob = 0.6 * abs(math.cos(phase * 2 * math.pi))
    ground = 39

    def leg(hip_x, s, w):
        # s: -1(뒤) ~ 1(앞) 발 위치
        foot_x = hip_x + s * 4.5
        lift = max(0.0, s) * 1.6  # 앞으로 내딛는 다리는 살짝 든다
        d.line([P(hip_x, 31 - bob), P(foot_x, ground - lift)], fill=INK, width=int(w * S))
        dot(foot_x + 0.8, ground - lift, w / 2 + 0.3)

    # 먼 쪽 다리 (조금 얇게)
    leg(26, -swing, 3.4)
    leg(46, swing, 3.4)

    # 꼬리
    d.polygon([P(17, 31 - bob), P(11, 34 - bob), P(17, 34 - bob)], fill=INK)
    # 몸 아래쪽 (배딱지)
    d.rounded_rectangle([P(16, 29 - bob), P(54, 34 - bob)], radius=2.5 * S, fill=INK)
    # 등딱지: 반원 돔
    d.pieslice([P(15, 12 - bob), P(55, 50 - bob)], 180, 360, fill=INK)
    # 등딱지 무늬: 투명한 가는 선으로 칸 나누기
    clear = (0, 0, 0, 0)
    for x0, x1 in ((24, 21), (35, 35), (46, 49)):
        d.line([P(x0, 16.5 - bob), P(x1, 29 - bob)], fill=clear, width=int(1.0 * S))
    d.arc([P(19, 18 - bob), P(51, 42 - bob)], 190, 350, fill=clear, width=int(1.0 * S))
    # 테두리 줄 (몸과 등딱지 사이)
    d.line([P(16, 30 - bob), P(54, 30 - bob)], fill=clear, width=int(0.9 * S))

    # 목과 머리 (천천히 앞뒤로)
    head_x = 61 + swing * 0.8
    head_y = 24 - bob
    d.line([P(52, 28 - bob), P(head_x - 2, head_y + 1)], fill=INK, width=int(4.2 * S))
    dot(head_x, head_y, 4.0)
    dot(head_x + 2.6, head_y + 0.8, 2.6)
    # 눈 (투명)
    dot(head_x + 1.0, head_y - 1.4, 1.0, fill=clear)

    # 가까운 쪽 다리 (굵게)
    leg(23, swing, 4.0)
    leg(49, -swing, 4.0)
    return im.resize((W, H), Image.LANCZOS)


if __name__ == "__main__":
    out = sys.argv[1]
    os.makedirs(out, exist_ok=True)
    for i, ph in enumerate(PHASES):
        frame(ph).save(os.path.join(out, f"frame_{i}.png"), optimize=True)
