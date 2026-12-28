"""영어 화면 검사 — 한글이 남았는지, 글자가 잘리는지 보고 창마다 그림을 남긴다. 끝에서 메뉴로 언어를 골라 본다.
    python -X utf8 tests/english_check.py <빈 작업 폴더>
창 메시지만 보내므로 쓰던 마우스와 키보드를 건드리지 않는다. `ko` 를 뒤에 붙이면 한국어 화면을 같은 차례로 찍는다.
"""
import os, pathlib, re, struct, subprocess, sys, time, winreg, zipfile
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from drive import *
W = pathlib.Path(sys.argv[1]).resolve(); W.mkdir(parents=True); LANG = sys.argv[2] if len(sys.argv) > 2 else 'en'
os.environ['APPKIT_LANG'] = LANG
GZ = str(EXE.parent / 'examples/gz.exe'); OPENER = r'C:\Windows\System32\where.exe'
for f, r, a in [('GetClientRect', w.BOOL, [w.HWND, ctypes.c_void_p]), ('DrawTextW', ctypes.c_int, [w.HDC, w.LPCWSTR, ctypes.c_int, ctypes.c_void_p, w.UINT]), ('GetDpiForWindow', w.UINT, [w.HWND]),
                ('GetMenuItemCount', ctypes.c_int, [w.HMENU]), ('GetMenuStringW', ctypes.c_int, [w.HMENU, w.UINT, w.LPWSTR, ctypes.c_int, w.UINT])]: getattr(u, f).restype, getattr(u, f).argtypes = r, a
good = bad = 0
def check(n, ok, *more):
    global good, bad; good += bool(ok); bad += not ok; print('통과' if ok else '실패', n, *(more if not ok else ()), flush=True)
def hangul(s): return LANG == 'en' and re.search('[가-힣「」]', s)
def look(a, h, n):
    """그림을 남기고, 이 창의 글마다 한글이 있는지와 제 칸에 다 들어가는지 본다."""
    time.sleep(.3); a.shot(h, W / f'{n}.png'); wrong = [a.text(h)] if hangul(a.text(h)) else []; d = u.GetDpiForWindow(h) / 96
    for c, t, k in a.children(h):
        if c not in ('Static', 'Button') or not t: continue
        if hangul(t): wrong.append(t)
        r, need = w.RECT(), w.RECT(); u.GetClientRect(k, ctypes.byref(r)); dc = u.GetDC(k); old = g.SelectObject(dc, u.SendMessageW(k, 0x31, 0, None))
        need.right = r.right; many = c == 'Static' and r.bottom > 26 * d; u.DrawTextW(dc, t, -1, ctypes.byref(need), 0x400 | 0x800 | (0x2010 if many else 0x20)); g.SelectObject(dc, old); u.ReleaseDC(k, dc)
        if c == 'Button' and r.right < 24 * d: continue      # 확인란의 글은 옆에 따로 있다
        if u.GetDlgCtrlID(w.HWND(k)) in (PATH, STATUS): continue      # 길면 말줄임표로 줄이는 줄
        if need.right > r.right - (8 * d if c == 'Button' else 0) or need.bottom > r.bottom + 1: wrong.append(f'잘림 {t!r} {need.right}x{need.bottom} > {r.right}x{r.bottom}')
    check(n, not wrong, wrong)
def menu(a, h, id, n):
    for _ in range(8):
        u.PostMessageW(h, 0x111, id, u.GetDlgItem(h, id)); m = None
        try: m = a.wait(lambda: windows(a.p.pid, '#32768'), t=2)[0]
        except TimeoutError: continue
        time.sleep(.4); hm = u.SendMessageW(m, 0x1E1, 0, None); s = []
        for i in range(u.GetMenuItemCount(hm)): b = ctypes.create_unicode_buffer(300); u.GetMenuStringW(hm, i, b, 300, 0x400); s.append(b.value)
        a.shot(m, W / f'{n}.png'); check(n, any(s) and not hangul(''.join(x for x in s if x != '한국어')), s); print('   ', ' | '.join(s)); u.PostMessageW(m, 0x100, 0x1B, 0); u.PostMessageW(h, 0x1F, 0, 0); return time.sleep(.4)
    check(n, False, '메뉴가 뜨지 않음')

def new(a, *old): return a.wait(lambda: next((x for x in a.dialogs() if x not in old), None), '다음 대화 상자')
def press(a, q, id): a.press(q, id); a.wait(lambda: q not in a.dialogs(), '닫힘'); time.sleep(.2)
def note(a, n): print('   ', a.status()); check(n, not hangul(a.status()), a.status())

src = W / 'src'; (src / 'Chapters/Notes').mkdir(parents=True); (src / 'Images').mkdir()
for i in range(1, 13): (src / f'Chapters/Chapter {i:02}.docx').write_bytes(os.urandom(18000 + i * 900))
for f, n in [('Chapters/Notes/outline.txt', 4000), ('Images/cover.png', 420000), ('Images/map.png', 260000), ('Budget 2026.xlsx', 36000), ('Read me.txt', 900), ('setup.exe', 5000), ('Schedule.pdf', 98000)]: (src / f).write_bytes(os.urandom(n // 2).hex().encode()[:n])
z = W / 'My Project.zip'; subprocess.run([GZ, 'c', z, *sorted(src.iterdir())], capture_output=True); s = W / 'Secret.zip'; subprocess.run([GZ, 'c', s, '-ptest1234', src / 'Read me.txt'], capture_output=True)

broken = W / 'Broken.zip'; broken.write_bytes(b'PK' + bytes(5000)); D = W / 'data'
COPIES, WORK = ('Edited copies', 'work') if LANG == 'en' else ('고친 사본', '작업')

a = App(D, z, DAPUMZIP_OPENER=OPENER); h = a.main(); a.wait(lambda: a.count() == 6, '목록'); look(a, h, '1 목록'); note(a, '상태 줄')
menu(a, h, MORE, '2 메뉴'); menu(a, h, NEW, '3 새로 압축 메뉴')
a.press(h, ALL); q = a.dialog(); look(a, q, '4 풀기'); a.write(a.edits(q)[0], 'x'); a.press(q, 1); m = new(a, q); look(a, m, '5 풀 곳을 잘못 적음'); press(a, m, 100)
a.write(a.edits(q)[0], str(src)); u.SendMessageW(u.GetDlgItem(q, 202), 0xF1, 0, None); a.press(q, 1); m = new(a, q); look(a, m, '6 겹침'); a.press(m, 102); q = new(a, m); look(a, q, '7 풀고 알림'); press(a, q, 100); note(a, '푼 뒤')
a.key(0x24); a.key(0x2E); q = a.dialog(); look(a, q, '8 지우기'); press(a, q, 101)
a.key(0x23); a.key(0x0D); q = a.dialog(); look(a, q, '9 실행 확인'); press(a, q, 100)      # setup.exe 가 마지막
a.key(0x26); a.key(0x0D); f = a.wait(lambda: list((D / WORK).rglob('f/*')), '꺼낸 파일')[0]; time.sleep(.6); note(a, '파일을 연 뒤')
f.write_bytes(b'edited'); a.wait(lambda: 'Put the edited' in a.status() or '다시 넣었습니다' in a.status(), '다시 넣기'); note(a, '고친 뒤'); c = D / COPIES; n = [p.name for p in c.iterdir()]; check('사본 이름', len(n) == 2 and not hangul(''.join(n)), n); print('   ', n)
k = ctypes.WinDLL('kernel32'); k.CreateFileW.restype = w.HANDLE; k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, ctypes.c_void_p, w.DWORD, w.DWORD, w.HANDLE]; k.CloseHandle.argtypes = [w.HANDLE]
hold = k.CreateFileW(str(f), 0x80000000, 3, None, 3, 0, None); a.close(); q = a.dialog(); look(a, q, '10 아직 열려 있음'); press(a, q, 100); k.CloseHandle(hold); f.write_bytes(b'just before'); a.p.kill(); a.p.wait()
# 꺼진 뒤 윈도 언어를 바꿔 다시 켠다. 앞 언어의 작업 폴더에서 살려 앞 언어의 사본 폴더에 넣어야 한다.
a = App(D, APPKIT_LANG='ko' if LANG == 'en' else 'en'); q = a.dialog(); check('언어를 바꿔도 되살림', len(list(c.iterdir())) == 3 and COPIES in a.texts(q) and sorted(p.name for p in D.iterdir() if p.is_dir()) == sorted([COPIES, WORK]), a.texts(q), list(D.iterdir())); press(a, q, 100); a.close(); a.p.wait(5)
D = W / 'data 2'; a = App(D, broken); h = a.main(); q = a.dialog(); look(a, q, '11 망가진 압축'); press(a, q, 100); look(a, h, '12 빈 창'); note(a, '빈 창의 상태 줄'); a.close(); a.p.wait(5)
a = App(D, s, DAPUMZIP_OPENER=OPENER); a.main(); a.wait(lambda: a.count() == 1); note(a, '암호 걸린 압축'); a.key(0x24); a.key(0x0D); q = a.dialog(); look(a, q, '13 암호'); a.write(a.edits(q)[0], 'x'); a.press(q, 1); q = new(a, q); look(a, q, '14 틀린 암호'); press(a, q, 2); a.close(); a.p.wait(5)
a = App(D, '/options', src / 'Budget 2026.xlsx', src / 'Schedule.pdf', src / 'Read me.txt'); q = a.dialog(); look(a, q, '15 새로 압축')
for i, v, n in [(0, '?', '이름'), (0, 'ok', ''), (1, str(W / 'none'), '폴더'), (1, str(W), ''), (3, 'x', '암호')]:
    a.write(a.edits(q)[i], v)
    if n: a.press(q, 1); m = new(a, q); look(a, m, f'16 잘못 적은 {n}'); press(a, m, 100)
a.press(q, 2); a.p.wait(5)
# 언어 고르기 — 윈도 언어를 한국어로 두고 메뉴에서 영어를 고른다. 등록은 시험용 키에만 한다.
REG = r'Software\DapumZipEnglishTest'; env = dict(APPKIT_LANG='ko', DAPUMZIP_REG=REG, DAPUMZIP_OPENER=OPENER); D = W / 'data 3'; z = W / 'Pick.zip'; subprocess.run([GZ, 'c', z, src / 'Read me.txt', src / 'Images'], capture_output=True)
def tree(p, wipe=False):
    o = []
    try: h = winreg.OpenKey(winreg.HKEY_CURRENT_USER, p, 0, winreg.KEY_ALL_ACCESS)
    except OSError: return o
    with h:
        subs, vals, _ = winreg.QueryInfoKey(h); o += [str(winreg.EnumValue(h, i)[1]) for i in range(vals)]
        for s in [winreg.EnumKey(h, i) for i in range(subs)]: o += tree(p + '\\' + s, wipe)
    if wipe: winreg.DeleteKey(winreg.HKEY_CURRENT_USER, p)
    return o
def pick(a, h):
    """「⋯」 메뉴의 끝에서 둘째 줄이 언어다."""
    for _ in range(8):
        u.PostMessageW(h, 0x111, MORE, u.GetDlgItem(h, MORE))
        try: m = a.wait(lambda: windows(a.p.pid, '#32768'), t=2)[0]
        except TimeoutError: continue
        time.sleep(.3); hm = u.SendMessageW(m, 0x1E1, 0, None); b = ctypes.create_unicode_buffer(300); u.GetMenuStringW(hm, u.GetMenuItemCount(hm) - 2, b, 300, 0x400)
        for v in (0x26, 0x26, 0x0D): u.PostMessageW(m, 0x100, v, 0); time.sleep(.15)
        time.sleep(.6); return b.value
def buttons(a, h): return [a.text(u.GetDlgItem(h, i)) for i in (OPEN, ALL, UP)]
KO, EN = ['열기', '모두 풀기', '↑ 위로'], ['Open', 'Extract all', '↑ Up']; korean = lambda s: re.search('[가-힣]', s); LANG = 'en'
a = App(D, z, **env); h = a.main(); a.wait(lambda: a.count() == 2, '목록'); check('고르기 전에는 윈도 언어', buttons(a, h) == KO and not (D / '언어.txt').exists(), buttons(a, h))
a.press(h, 121); press(a, a.dialog(), 100); check('등록한 글은 한국어', '여기에 풀기' in tree(REG))
a.key(0x23); a.key(0x0D); f = a.wait(lambda: list((D / '작업').rglob('f/*')), '꺼낸 파일')[0]; time.sleep(.6)
n = pick(a, h); check('한국어 메뉴의 언어 이름', n == 'English', n); check('바로 영어로', buttons(a, h) == EN and a.text(h).endswith('DapumZip'), buttons(a, h), a.text(h)); look(a, h, '17 영어를 고른 뒤'); check('고른 것을 적음', (D / '언어.txt').read_text() == 'en')
v = tree(REG); check('등록한 글도 영어로', 'Extract here' in v and not korean(''.join(x for x in v if str(EXE).lower() not in x.lower())), v)
f.write_bytes(b'edited after switching'); a.wait(lambda: 'Put the edited' in a.status(), '다시 넣기'); check('열어 둔 파일도 그대로 들어감', zipfile.ZipFile(z).read(f.name) == b'edited after switching'); a.close(); a.p.wait(5)
a = App(D, **env); h = a.main(); time.sleep(.5); check('다시 켜도 영어', buttons(a, h) == EN, buttons(a, h)); look(a, h, '18 다시 켠 뒤'); n = pick(a, h); check('영어 메뉴의 언어 이름', n == '한국어', n); check('다시 한국어로', buttons(a, h) == KO and a.text(h) == '다품집' and '여기에 풀기' in tree(REG), buttons(a, h)); a.shot(h, W / '19 한국어로 돌아옴.png'); a.close(); a.p.wait(5)
a = App(D, **dict(env, APPKIT_LANG='en')); h = a.main(); time.sleep(.5); check('고른 것이 윈도 언어보다 먼저', buttons(a, h) == KO, buttons(a, h)); a.press(h, 121); press(a, a.dialog(), 100); check('해제하면 남는 글이 없음', not [x for x in tree(REG) if x]); a.close(); a.p.wait(5); assert REG.endswith('EnglishTest'); tree(REG, True)
print(f'\n통과 {good} · 실패 {bad}'); sys.exit(bool(bad))
