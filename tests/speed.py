"""반디집과 번갈아 속도를 잰다.  python -X utf8 tests/speed.py <파일 많은 폴더> <빈 작업 폴더>"""
import ctypes, os, pathlib, subprocess, sys, time
from ctypes import wintypes as w
HERE = pathlib.Path(__file__).resolve().parent.parent
GZ = str(HERE / 'target/release/examples/gz.exe')
BZ = r'C:\Program Files\Bandizip\bz.exe'
src, out = sys.argv[1], pathlib.Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
k = ctypes.WinDLL('kernel32')
k.SetProcessInformation.argtypes = [w.HANDLE, ctypes.c_int, ctypes.c_void_p, w.DWORD]


def run(*a):
    t = time.perf_counter()
    p = subprocess.Popen([str(x) for x in a], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
    # 가려진 창에서 띄우면 느린 코어로 몰리므로 둘 다 막는다.
    k.SetProcessInformation(int(p._handle), 4, (w.ULONG * 3)(1, 1, 0), 12)
    rc = p.wait()
    return time.perf_counter() - t, rc


big = out / 'big.bin'
with open(big, 'wb') as f:
    for p in sorted(pathlib.Path(src).rglob('*')):
        if p.is_file() and f.tell() < 500e6:
            f.write(p.read_bytes())
for r in range(1, 4):
    for name, what in (('여러 파일', src), ('큰 파일', big)):
        g, b = out / f'g{r}.zip', out / f'b{r}.zip'
        g.unlink(missing_ok=True); b.unlink(missing_ok=True)
        tb, _ = run(BZ, 'c', '-y', '-r', '-fmt:zip', '-l:5', b, what)
        tg, _ = run(GZ, 'c', g, what)
        print(f'{r}회 만들기 {name}: 반디집 {tb:5.1f}초 {b.stat().st_size/1e6:6.1f}MB | 다품집 {tg:5.1f}초 {g.stat().st_size/1e6:6.1f}MB', flush=True)
        if name == '여러 파일' and r < 3:
            tb, cb = run(BZ, 'x', '-y', f'-o:{out / f"xb{r}"}', b)
            tg, cg = run(GZ, 'x', b, out / f'xg{r}')
            print(f'{r}회 풀기 {name}: 반디집 {tb:5.1f}초({cb}) | 다품집 {tg:5.1f}초({cg})', flush=True)
