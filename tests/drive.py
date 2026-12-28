"""다품집 창을 마우스 없이 부리는 도구. 창 메시지만 보내므로 쓰던 마우스와 키보드를 건드리지 않는다."""
import ctypes, os, pathlib, subprocess, time
from ctypes import wintypes as w
from PIL import Image
u, g = ctypes.WinDLL('user32'), ctypes.WinDLL('gdi32')
ctypes.WinDLL('user32').SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
for f, r, a in [('FindWindowExW', w.HWND, [w.HWND, w.HWND, w.LPCWSTR, w.LPCWSTR]), ('GetDlgItem', w.HWND, [w.HWND, ctypes.c_int]),
                ('SendMessageW', ctypes.c_ssize_t, [w.HWND, w.UINT, ctypes.c_size_t, ctypes.c_void_p]),
                ('PostMessageW', w.BOOL, [w.HWND, w.UINT, ctypes.c_size_t, ctypes.c_ssize_t]),
                ('GetWindowRect', w.BOOL, [w.HWND, ctypes.c_void_p]), ('PrintWindow', w.BOOL, [w.HWND, w.HDC, w.UINT]),
                ('GetDC', w.HDC, [w.HWND]), ('ReleaseDC', ctypes.c_int, [w.HWND, w.HDC]), ('IsWindowEnabled', w.BOOL, [w.HWND]),
                ('GetWindowThreadProcessId', w.DWORD, [w.HWND, ctypes.c_void_p]), ('GetClassNameW', ctypes.c_int, [w.HWND, w.LPWSTR, ctypes.c_int])]:
    getattr(u, f).restype, getattr(u, f).argtypes = r, a
for f, r, a in [('CreateCompatibleDC', w.HDC, [w.HDC]), ('CreateCompatibleBitmap', w.HBITMAP, [w.HDC, ctypes.c_int, ctypes.c_int]),
                ('SelectObject', w.HGDIOBJ, [w.HDC, w.HGDIOBJ]), ('DeleteObject', w.BOOL, [w.HGDIOBJ]), ('DeleteDC', w.BOOL, [w.HDC]),
                ('GetDIBits', ctypes.c_int, [w.HDC, w.HBITMAP, w.UINT, w.UINT, ctypes.c_void_p, ctypes.c_void_p, w.UINT])]:
    getattr(g, f).restype, getattr(g, f).argtypes = r, a
EXE = pathlib.Path(__file__).resolve().parent.parent / 'target/release/dapumzip.exe'
OPEN, NEW, ALL, SOME, ADD, REMOVE, MORE, UP, LIST, PATH, STATUS = 101, 102, 103, 104, 105, 106, 107, 108, 109, 110, 9001


def windows(pid, cls):
    out, h = [], None
    while h := u.FindWindowExW(None, h, cls, None):
        p = w.DWORD()
        u.GetWindowThreadProcessId(h, ctypes.byref(p))
        if p.value == pid and u.IsWindowVisible(w.HWND(h)):
            out.append(h)
    return out


class App:
    def __init__(self, data, *args, **env):
        si = subprocess.STARTUPINFO(); si.dwFlags = 1; si.wShowWindow = 4  # 앞으로 나오지 않게
        e = dict(os.environ, DAPUMZIP_DATA=str(data), DAPUMZIP_ENGINE=str(EXE.parent.parent.parent / 'engine/7zz.exe'), **env)
        self.p = subprocess.Popen([str(EXE), *map(str, args)], env=e, startupinfo=si)

    def wait(self, f, what='', t=10):
        end = time.time() + t
        while time.time() < end:
            if r := f():
                return r
            time.sleep(.05)
        raise TimeoutError(what or '기다린 창이 오지 않음')

    def main(self): return self.wait(lambda: windows(self.p.pid, 'DapumZipMain'), '본 창')[0]
    def dialog(self, t=10): return self.wait(lambda: windows(self.p.pid, 'DapumZipDialog'), '대화 상자', t)[-1]
    def dialogs(self): return windows(self.p.pid, 'DapumZipDialog')

    def text(self, h):
        n = u.SendMessageW(h, 14, 0, None); b = ctypes.create_unicode_buffer(n + 1)
        u.SendMessageW(h, 13, n + 1, b); return b.value

    def status(self): return self.text(u.GetDlgItem(self.main(), STATUS))
    def count(self): return u.SendMessageW(u.GetDlgItem(self.main(), LIST), 0x1004, 0, None)
    def key(self, vk):
        l = u.GetDlgItem(self.main(), LIST); u.PostMessageW(l, 0x100, vk, 0); u.PostMessageW(l, 0x101, vk, 0); time.sleep(.15)
    def press(self, h, id): u.PostMessageW(h, 0x111, id, u.GetDlgItem(h, id) or 0)

    def children(self, h):
        out, c = [], None
        while c := u.FindWindowExW(h, c, None, None):
            b = ctypes.create_unicode_buffer(64); u.GetClassNameW(c, b, 64); out.append((b.value, self.text(c), c))
        return out

    def texts(self, h): return '\n'.join(t for c, t, _ in self.children(h) if c == 'Static')
    def edits(self, h): return [c for k, _, c in self.children(h) if k == 'Edit']
    def write(self, h, s): u.SendMessageW(h, 12, 0, ctypes.c_wchar_p(s))

    def shot(self, h, path):
        r = w.RECT(); u.GetWindowRect(h, ctypes.byref(r)); W, H = r.right - r.left, r.bottom - r.top
        dc = u.GetDC(None); m = g.CreateCompatibleDC(dc); b = g.CreateCompatibleBitmap(dc, W, H); g.SelectObject(m, b)
        u.PrintWindow(h, m, 2)
        head = (ctypes.c_int32 * 10)(40, W, -H, 1 | 32 << 16, 0, 0, 0, 0, 0, 0); buf = ctypes.create_string_buffer(W * H * 4)
        g.GetDIBits(m, b, 0, H, buf, head, 0)
        Image.frombuffer('RGB', (W, H), buf, 'raw', 'BGRX', 0, 1).save(path)
        g.DeleteObject(b); g.DeleteDC(m); u.ReleaseDC(None, dc)

    def close(self):
        u.PostMessageW(self.main(), 0x10, 0, 0)
