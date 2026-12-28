"""실제 창으로 하는 검사 — 압축 안 파일 고치기, 암호, 추가·지우기, 닫을 때 지키기, 메뉴 명령.
    python -X utf8 tests/window_check.py <빈 작업 폴더>
"""
import itertools, os, pathlib, subprocess, sys, time, zipfile
from concurrent.futures import ThreadPoolExecutor
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from drive import *
W = pathlib.Path(sys.argv[1]).resolve(); W.mkdir(parents=True, exist_ok=True)
GZ = str(EXE.parent / 'examples/gz.exe'); Z7 = str(EXE.parent.parent.parent / 'engine/7zz.exe')
OPENER = r'C:\Windows\System32\where.exe'  # 아무 일도 하지 않고 끝나는 프로그램
os.environ['DAPUMZIP_ENGINE'] = Z7
results = []
def check(n, ok, note=''): results.append((n, bool(ok), str(note)))
def gz(*a): return subprocess.run([GZ, *map(str, a)], capture_output=True).stdout.decode('utf-8', 'replace')
turn = itertools.count()      # 함께 도는 검사가 같은 폴더에 풀지 않게
def body(z, name, pw=''):
    d = W / f'읽기{next(turn)}'; gz('x', z, d, *([f'-p{pw}'] if pw else [])); p = d / name
    return p.read_text('utf-8') if p.exists() else None
def copies(d): return sorted(p.name[18:] for p in (d / '고친 사본').glob('*'))
def work(d): return [p for p in (d / '작업').rglob('*') if p.is_file() and p.name not in ('base', 'lock')]


def edit(kind, pw):
    d = W / f'고치기 {kind}'; d.mkdir(); (d / 's').mkdir()
    (d / 's/원고.txt').write_text('처음', 'utf-8'); (d / 's/다른 것.txt').write_text('그대로', 'utf-8')
    z = d / '묶음.zip'; gz('c', z, *([f'-p{pw}'] if pw else []), d / 's/원고.txt', d / 's/다른 것.txt')
    a = App(d / 'data', z, DAPUMZIP_OPENER=OPENER); h = a.main(); a.wait(lambda: a.count() == 2, '목록')
    a.key(0x24); a.key(0x28); a.key(0x0D)
    if pw:
        q = a.dialog(); check(f'{kind}: 암호를 물음', '암호' in a.texts(q), a.texts(q))
        a.write(a.edits(q)[0], '틀림'); a.press(q, 1); time.sleep(.4)
        q = a.dialog(); check(f'{kind}: 틀린 암호를 알림', '맞지 않습니다' in a.texts(q), a.texts(q))
        a.write(a.edits(q)[0], pw); a.press(q, 1)
    f = a.wait(lambda: work(d / 'data'), '꺼낸 파일')[0]
    check(f'{kind}: 두 번 눌러 꺼냄', f.name == '원고.txt' and f.read_text('utf-8') == '처음', f)
    for n in ('고친 것 하나', '고친 것 둘이요'):
        time.sleep(.3); f.write_text(n, 'utf-8')
        try: a.wait(lambda: body(z, '원고.txt', pw) == n, '다시 넣기', 8); ok = True
        except TimeoutError: ok = False
        check(f'{kind}: 저장하면 압축에 들어감 ({n})', ok, a.status())
    check(f'{kind}: 다른 파일은 그대로', body(z, '다른 것.txt', pw) == '그대로')
    if pw: check(f'{kind}: 암호가 풀리지 않음', all(i.flag_bits & 1 for i in zipfile.ZipFile(z).infolist()))
    check(f'{kind}: 사본 셋', copies(d / 'data') == ['(고치기 전) 원고.txt', '원고.txt', '원고.txt'], copies(d / 'data'))
    a.wait(lambda: '다시 넣었습니다' in a.status(), '알림'); a.shot(h, W / f'{kind}.png')
    # 저장하자마자 닫아도 들어가야 한다.
    f.write_text('닫기 직전', 'utf-8'); a.close(); a.p.wait(10)
    check(f'{kind}: 닫기 직전에 저장한 것', body(z, '원고.txt', pw) == '닫기 직전')
    check(f'{kind}: 작업 폴더를 치움', not list((d / 'data/작업').rglob('*')), list((d / 'data/작업').rglob('*')))


def locked():
    """압축이 다른 프로그램에 잡혀 있을 때, 원고가 열려 있을 때, 강제로 꺼졌을 때."""
    d = W / '잡힘'; d.mkdir(); (d / '원고.txt').write_text('처음', 'utf-8'); z = d / '묶음.zip'; gz('c', z, d / '원고.txt')
    a = App(d / 'data', z, DAPUMZIP_OPENER=OPENER); a.main(); a.wait(lambda: a.count() == 1); a.key(0x24); a.key(0x0D)
    f = a.wait(lambda: work(d / 'data'))[0]
    k = ctypes.WinDLL('kernel32'); k.CreateFileW.restype = w.HANDLE; k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, ctypes.c_void_p, w.DWORD, w.DWORD, w.HANDLE]; k.CloseHandle.argtypes = [w.HANDLE]
    hold = k.CreateFileW(str(z), 0x80000000, 1, None, 3, 0, None)
    f.write_text('잡힌 동안 고침', 'utf-8')
    a.wait(lambda: '넣지 못했습니다' in a.status(), '실패 알림'); check('잡힌 압축: 실패를 알리고 사본은 남김', '원고.txt' in copies(d / 'data'), a.status())
    check('잡힌 압축: 옛 압축은 멀쩡함', body(z, '원고.txt') == '처음'); k.CloseHandle(hold)
    a.wait(lambda: body(z, '원고.txt') == '잡힌 동안 고침', '다시 넣기', 8); check('잡힌 압축: 풀리면 스스로 다시 넣음', True)
    hold = k.CreateFileW(str(f), 0x80000000, 3, None, 3, 0, None)
    a.close(); q = a.dialog(); check('원고가 열려 있으면 닫기 전에 물음', '아직 열려' in a.texts(q), a.texts(q)); a.shot(q, W / '열림.png')
    a.press(q, 100); time.sleep(.5); check('돌아가기를 누르면 닫히지 않음', a.p.poll() is None and not a.dialogs()); k.CloseHandle(hold)
    f.write_text('꺼지기 직전', 'utf-8'); a.p.kill(); a.p.wait()
    b = App(d / 'data'); q = b.dialog(); check('강제로 꺼진 뒤 다시 켜면 살려 냄', '(되살림) 원고.txt' in copies(d / 'data') and '옮겨 두었습니다' in b.texts(q), copies(d / 'data'))
    b.press(q, 100); time.sleep(.3); b.close(); b.p.wait(5); check('살린 뒤 작업 폴더를 치움', not work(d / 'data'))


def other():
    """7z 는 읽기 전용이지만 고친 사본은 남는다."""
    d = W / '세븐집'; d.mkdir(); (d / '글.txt').write_text('처음', 'utf-8'); subprocess.run([Z7, 'a', d / 'a.7z', d / '글.txt'], capture_output=True)
    a = App(d / 'data', d / 'a.7z', DAPUMZIP_OPENER=OPENER); h = a.main(); a.wait(lambda: a.count() == 1)
    check('7z: 추가·지우기가 꺼짐', not u.IsWindowEnabled(u.GetDlgItem(h, ADD)))
    a.key(0x24); a.key(0x0D); f = a.wait(lambda: work(d / 'data'))[0]; time.sleep(.3); f.write_text('고침', 'utf-8')
    a.wait(lambda: '원고.txt' in copies(d / 'data') or '글.txt' in copies(d / 'data'), '사본', 6); check('7z: 사본을 남김', True)
    a.press(h, ALL); q = a.dialog(); a.write(a.edits(q)[0], str(d / '풀림')); b = [c for k, t, c in a.children(q) if t == '끝나면 폴더 열기' and k == 'Button'][0]
    u.SendMessageW(b, 0xF1, 0, None); a.press(q, 1); a.wait(lambda: (d / '풀림/글.txt').exists(), '풀기'); check('7z: 모두 풀기', (d / '풀림/글.txt').read_text('utf-8') == '처음')
    time.sleep(.3); a.key(0x24); a.key(0x20)
    a.press(h, SOME); q = a.dialog(); a.write(a.edits(q)[0], str(d / '풀림')); a.press(q, 1); time.sleep(.5)
    q = a.dialog(); check('겹치면 어떻게 할지 물음', '이미 1개' in a.texts(q), a.texts(q)); a.shot(q, W / '겹침.png'); a.press(q, 103); time.sleep(.3)
    a.close(); a.p.wait(5)


def delete():
    d = W / '지우기'; d.mkdir(); [(d / f'{i}.txt').write_text(str(i)) for i in range(3)]; z = d / 'a.zip'; gz('c', z, *[d / f'{i}.txt' for i in range(3)])
    a = App(d / 'data', z); a.main(); a.wait(lambda: a.count() == 3); a.key(0x24); a.key(0x2E); q = a.dialog(); a.press(q, 100)
    a.wait(lambda: a.count() == 2, '지우기'); check('지우기', body(z, '0.txt') is None and body(z, '1.txt') == '1'); a.close(); a.p.wait(5)


def verbs():
    d = W / '메뉴'; d.mkdir(); fs = []
    for i in range(12): p = d / f'원고 {i}.txt'; p.write_text(f'{i}', 'utf-8'); fs.append(p)
    with ThreadPoolExecutor(12) as ex: ps = list(ex.map(lambda f: App(d / 'data', '/zip', f), fs))
    rc = [p.p.wait(15) for p in ps]; zs = list(d.glob('*.zip'))
    check('여러 파일을 골라도 압축은 하나', len(zs) == 1 and zs[0].name == '메뉴.zip' and len(zipfile.ZipFile(zs[0]).namelist()) == 12, [z.name for z in zs])
    e = d / 'e'; e.mkdir(); z = e / '묶음.zip'; z.write_bytes(zs[0].read_bytes()) if zs else None
    check('폴더로 풀기', App(d / 'data', '/folder', z).p.wait(10) == 0 and len(list((e / '묶음').iterdir())) == 12)
    check('여기에 풀기', App(d / 'data', '/here', z).p.wait(10) == 0 and (e / '원고 3.txt').exists())
    (d / '폴더').mkdir(); (d / '폴더/a.txt').write_text('a'); App(d / 'data', '/zip', d / '폴더').p.wait(10); (e / '폴더.zip').write_bytes((d / '폴더.zip').read_bytes())
    App(d / 'data', '/folder', e / '폴더.zip').p.wait(10); check('폴더 하나짜리는 겹쳐 만들지 않음', (e / '폴더/a.txt').exists() and not (e / '폴더/폴더').exists())


def split():
    d = W / '나누기'; d.mkdir(); p = d / '난수.bin'; p.write_bytes(os.urandom(3_500_000)); a = App(d / 'data', '/options', p); q = a.dialog()
    combo = [c for k, _, c in a.children(q) if k == 'ComboBox'][0]; u.SendMessageW(combo, 0x14E, 4, None); u.PostMessageW(q, 0x111, 202 | 1 << 16, combo); time.sleep(.3)
    e = a.edits(q); a.write(e[2], '1'); a.write(e[3], 'pass1234'); a.write(e[4], 'pass'); a.press(q, 1); time.sleep(.4)
    m = [x for x in a.dialogs() if '다릅니다' in a.texts(x)]; check('암호 확인이 다르면 막음', m); a.shot(q, W / '새로 압축.png')
    if m: a.press(m[0], 100); time.sleep(.3)
    a.write(e[4], 'pass1234'); a.press(q, 1); a.p.wait(10)
    check('나눠서·암호로 압축', sorted(x.name for x in d.glob('난수.z*')) == ['난수.z01', '난수.z02', '난수.z03', '난수.zip'], [x.name for x in d.glob('*')])
    d2 = d / 'out'; gz('x', d / '난수.zip', d2, '-ppass1234'); check('  다시 풀면 같음', (d2 / '난수.bin').read_bytes() == p.read_bytes())


def guard(f, *a):
    try: f(*a)
    except Exception as e: check(f'{f.__name__}{a} 멈춤', False, repr(e))
with ThreadPoolExecutor(4) as ex:
    for j in [ex.submit(guard, *t) for t in ((edit, '보통', ''), (edit, '암호', 'test1234'), (locked,), (other,), (delete,), (verbs,), (split,))]: j.result()
for n, ok, note in results: print('통과' if ok else '실패', n, '' if ok else '\n     ' + note[:500])
print(f'\n{len(results)}개 가운데 {sum(r[1] for r in results)}개 통과'); sys.exit(not all(r[1] for r in results))
