"""아이콘 두 개를 그린다. 붉은 인장 하나가 바탕 — 프로그램은 인장, 압축 파일은 「다품」 인장을 세로로 붙이고 끈으로 묶은 비취색 책.
압축 파일은 탐색기의 흰 배경에 놓이므로 바탕을 짙은 색으로 칠한다(흰 종이 뭉치는 배경에 묻혀 잘 안 보였음).
    python -X utf8 app/res/make_icons.py
"""
import pathlib
from PIL import Image, ImageDraw
HERE = pathlib.Path(__file__).parent
RED, PAPER = (196, 58, 44), (250, 246, 236)
COVER, BACK, LIGHT, STRING = (18, 140, 126), (8, 92, 84), (52, 172, 156), (255, 236, 196)
N = 1024


def pum(d, x, y, s, fill):
    """「품」을 도장 글씨처럼 네모난 획으로 새긴다."""
    k = .1
    def bar(a, b, c, e):
        d.rectangle([x + a * s, y + b * s, x + c * s, y + e * s], fill=fill)
    bar(.08, 0, .92, k); bar(.08, .27, .92, .27 + k)                        # ㅍ
    bar(.26, k, .26 + k, .27); bar(.64, k, .64 + k, .27)
    bar(-.02, .45, 1.02, .45 + k); bar(.45, .55, .45 + k, .66)              # ㅜ
    bar(.16, .66, .84, .66 + k); bar(.16, .91, .84, .91 + k)                # ㅁ
    bar(.16, .66, .16 + k, 1.01); bar(.84 - k, .66, .84, 1.01)


def da(d, x, y, s, fill):
    """「다」. 「품」과 같은 굵기."""
    k = .1
    def bar(a, b, c, e):
        d.rectangle([x + a * s, y + b * s, x + c * s, y + e * s], fill=fill)
    bar(.02, .1, .6, .1 + k); bar(.02, .1, .02 + k, .86); bar(.02, .76, .6, .86)    # ㄷ
    bar(.74, 0, .74 + k, 1.01); bar(.74, .42, 1.02, .42 + k)                        # ㅏ


def app():
    im = Image.new('RGBA', (N, N)); d = ImageDraw.Draw(im)
    d.rounded_rectangle([40, 40, 984, 984], 170, fill=RED)
    d.rounded_rectangle([104, 104, 920, 920], 110, outline=PAPER, width=34)
    pum(d, 250, 236, 524, PAPER)
    return im


def pack():
    im = Image.new('RGBA', (N, N)); d = ImageDraw.Draw(im)
    d.rounded_rectangle([110, 40, 914, 984], 80, fill=BACK)                 # 뒤표지
    d.rounded_rectangle([146, 800, 914, 944], 50, fill=PAPER)               # 책 배
    d.rounded_rectangle([110, 40, 914, 896], 80, fill=LIGHT)                # 앞표지와 위쪽의 밝은 테
    d.rounded_rectangle([110, 76, 914, 896], 80, fill=COVER)
    d.rectangle([110, 170, 914, 240], fill=STRING); d.rectangle([250, 40, 320, 984], fill=STRING)
    d.rounded_rectangle([470, 110, 870, 860], 70, fill=RED, outline=PAPER, width=26)
    da(d, 550, 190, 250, PAPER); pum(d, 545, 520, 250, PAPER)
    return im


def pack_small(s):
    """24픽셀까지는 글자가 뭉개지므로 표지·끈·인장만 픽셀에 맞춰 그린다."""
    k = 32; im = Image.new('RGBA', (s * k, s * k)); d = ImageDraw.Draw(im)
    def box(x, y, x2, y2, fill, r=0):
        d.rounded_rectangle([x * k, y * k, x2 * k - 1, y2 * k - 1], r * k, fill=fill)
    m, w, c = 1, max(1, round(s / 14)), round(s * .24)
    box(m, 0, s - m, s, BACK, 2); box(m, 0, s - m, s - 1, COVER, 2)
    box(m, round(s * .17), s - m, round(s * .17) + w, STRING); box(c, 0, c + w, s, STRING)
    e, q, top, end = s - m - 1, round(s * .44), max(1, round(s * .1)), s - 2
    box(e - q, top, e, end, PAPER, 1); box(e - q + 1, top + 1, e - 1, end - 1, RED)
    return im


for name, f in (('app', app), ('pack', pack)):
    im = f()
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    small = [(pack_small(s) if f is pack and s <= 24 else im).resize((s, s), Image.LANCZOS) for s in sizes]
    small[-1].save(HERE / f'{name}.ico', sizes=[(s, s) for s in sizes], append_images=small[:-1])
    if __name__ == '__main__':
        sheet = Image.new('RGB', (640, 560), 'white'); sheet.paste((32, 32, 32), (0, 280, 640, 560)); x = 10
        for s in (256, 128, 48, 32, 24, 20, 16):
            i = small[sizes.index(s)]; sheet.paste(i, (x, 10), i); sheet.paste(i, (x, 290), i); x += s + 14
        import sys
        if len(sys.argv) > 1: sheet.save(pathlib.Path(sys.argv[1]) / f'{name}.png')
