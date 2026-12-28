"""4GB 를 넘는 파일과 6만 5천 개를 넘는 파일.  python -X utf8 tests/large_check.py <작업 폴더> big|many  (빈 공간 5GB)"""
import os, pathlib, subprocess, sys, time, zipfile
from concurrent.futures import ThreadPoolExecutor
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from drive import *
W = pathlib.Path(sys.argv[1]).resolve(); W.mkdir(parents=True, exist_ok=True)
GZ = str(EXE.parent / 'examples/gz.exe'); Z7 = str(EXE.parent.parent.parent / 'engine/7zz.exe')
def run(*a, **k): return subprocess.run([str(x) for x in a], capture_output=True, **k).stdout.decode('utf-8', 'replace')


def big():
    p = W / '큰 것.dat'
    if not p.exists():
        with open(p, 'wb') as f:
            f.write(b'start'); f.seek(4_699_999_000); f.write(b'end')
    # 새로 쓴 큰 파일은 처음 열 때 백신이 통째로 검사하느라 막힌다. 그 시간은 따로 기다린다.
    t = time.time(); open(p, 'rb').close(); print(f'백신 검사를 기다림 {time.time() - t:.1f}초')
    a = App(W / 'd', '/zip', p); d = a.dialog(20); time.sleep(.6); a.shot(d, W / '진행.png'); print('진행 창:', repr(a.texts(d)))
    print('큰 파일 만들기', a.p.wait(60), end=' '); z = W / '큰 것.zip'; print(z.stat().st_size)
    print('  7-Zip 검사', 'Everything is Ok' in run(Z7, 't', z), '| 목록 크기', run(GZ, 'l', z).split('\t')[1].split()[0])
    # 멈추면 반쪽 파일이 남지 않아야 한다.
    a = App(W / 'd', '/zip', p); d = a.dialog(20); time.sleep(.3); a.press(d, 2); rc = a.p.wait(10)
    print('취소', rc, '남은 것', [x.name for x in W.iterdir() if 'tmp' in x.name or '(2)' in x.name])


def many():
    d = W / '많음'; d.mkdir()
    def mk(i):
        (d / str(i)).mkdir()
        for j in range(700): (d / str(i) / f'{j}.txt').write_bytes(b'%d' % j)
    with ThreadPoolExecutor(12) as ex: list(ex.map(mk, range(100)))
    z = W / 'many.zip'; print('7만 개 만들기', run(GZ, 'c', z, d).strip().replace('\n', ' '))
    print('  7-Zip', 'Everything is Ok' in run(Z7, 't', z), '| 파이썬', len(zipfile.ZipFile(z).namelist()), '| 다품집', len(run(GZ, 'l', z).splitlines()) - 1)


{'big': big, 'many': many}[sys.argv[2]]()
