"""진짜 한글로 압축 안의 hwp 를 고쳐 본다. 한글 창은 띄우지 않는다.
    python -X utf8 tests/hwp_check.py <빈 작업 폴더>
"""
import os, pathlib, subprocess, sys, time
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from drive import *
import win32com.client as com
W = pathlib.Path(sys.argv[1]).resolve(); W.mkdir(parents=True)
GZ = str(EXE.parent / 'examples/gz.exe')
hwp = com.DispatchEx('HWPFrame.HwpObject')
try:
    print('보안 모듈', hwp.RegisterModule('FilePathCheckDLL', 'FilePathCheckerModule'))
    def put(s):
        a = hwp.HParameterSet.HInsertText; hwp.HAction.GetDefault('InsertText', a.HSet); a.Text = s; hwp.HAction.Execute('InsertText', a.HSet)
    def read(p, x=None):
        n = W / f'r{time.time_ns()}'; subprocess.run([GZ, 'x', str(p), str(n)], capture_output=True); return (n / '원고.hwp').read_bytes()
    put('처음 쓴 원고'); src = W / '원고.hwp'; hwp.SaveAs(str(src), 'HWP', ''); hwp.Clear(1)
    z = W / '원고 묶음.zip'; subprocess.run([GZ, 'c', str(z), str(src)], capture_output=True)
    a = App(W / 'data', z, DAPUMZIP_OPENER=r'C:\Windows\System32\where.exe'); a.main(); a.wait(lambda: a.count() == 1); a.key(0x24); a.key(0x0D)
    f = a.wait(lambda: [p for p in (W / 'data/작업').rglob('*.hwp')], '꺼내기')[0]; time.sleep(.5)
    print('한글로 열기', hwp.Open(str(f), 'HWP', ''))
    for i in (1, 2):
        hwp.MovePos(3); put(f' 고친 문장 {i}'); t = time.time(); print(f'{i}번째 저장', hwp.Save(True))
        try:
            a.wait(lambda: read(z) == f.read_bytes() and '다시 넣었습니다' in a.status(), t=10); print(f'  한글을 켜 둔 채 압축에 들어감 {time.time() - t:.1f}초')
        except Exception as e: print('  들어가지 않음', repr(e), a.status())
        time.sleep(1)
    print('작업 폴더에 생긴 것', [p.name for p in f.parent.iterdir()])
    a.close(); time.sleep(1); d = a.dialogs(); print('켜 둔 채 닫으면', repr(a.texts(d[0])[:40]) if d else '묻지 않음')
    if d: a.press(d[0], 100); time.sleep(.3)
    hwp.Clear(1)
    if a.p.poll() is None: a.close(); a.p.wait(8)
    n = W / 'last'; subprocess.run([GZ, 'x', str(z), str(n)], capture_output=True); hwp.Open(str(n / '원고.hwp'), 'HWP', '')
    print('압축에서 꺼낸 글:', hwp.GetTextFile('TEXT', '').strip()); hwp.Clear(1)
    print('사본', sorted(p.name for p in (W / 'data/고친 사본').iterdir())); print('남은 작업', [str(p) for p in (W / 'data/작업').rglob('*')])
finally:
    hwp.Quit()
