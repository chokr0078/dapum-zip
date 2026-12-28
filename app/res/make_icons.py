"""아이콘 두 개를 그린다. 붉은 인장 하나가 바탕 — 프로그램은 인장, 압축 파일은 끈으로 묶은 원고 뭉치.
    python -X utf8 app/res/make_icons.py
"""
import pathlib
from PIL import Image, ImageDraw
HERE = pathlib.Path(__file__).parent
RED, DARK, PAPER, EDGE, STRING = (196, 58, 44), (150, 38, 30), (250, 246, 236), (196, 184, 160), (120, 92, 60)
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


def app():
    im = Image.new('RGBA', (N, N)); d = ImageDraw.Draw(im)
    d.rounded_rectangle([40, 40, 984, 984], 170, fill=RED)
    d.rounded_rectangle([104, 104, 920, 920], 110, outline=PAPER, width=34)
    pum(d, 250, 236, 524, PAPER)
    return im


def pack():
    im = Image.new('RGBA', (N, N)); d = ImageDraw.Draw(im)
    for i, off in enumerate((56, 28, 0)):
        d.rounded_rectangle([130 + off, 50 + off, 838 + off, 918 + off], 40, fill=PAPER if i == 2 else (226, 218, 200), outline=EDGE, width=14)
    for y in (190, 290):
        d.rectangle([220, y, 748, y + 34], fill=(206, 198, 180))
    d.rectangle([130, 440, 838, 500], fill=STRING); d.rectangle([330, 50, 390, 918], fill=STRING)
    d.rounded_rectangle([450, 540, 930, 1010], 80, fill=RED, outline=DARK, width=12)
    pum(d, 560, 632, 262, PAPER)
    return im


for name, f in (('app', app), ('pack', pack)):
    im = f()
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    small = [im.resize((s, s), Image.LANCZOS) for s in sizes]
    small[-1].save(HERE / f'{name}.ico', sizes=[(s, s) for s in sizes], append_images=small[:-1])
    if __name__ == '__main__':
        sheet = Image.new('RGB', (600, 280), (32, 32, 32)); x = 10
        for s in (256, 128, 48, 32, 16):
            i = small[sizes.index(s)]; sheet.paste(i, (x, 10), i); x += s + 14
        import sys
        if len(sys.argv) > 1: sheet.save(pathlib.Path(sys.argv[1]) / f'{name}.png')
