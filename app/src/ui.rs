//! 윈도 기본 창을 어두운 색으로 쓰기 위한 바탕 — 색·글꼴·대화 상자·진행 창·파일 고르기.

use crate::lang::{english, t};
use crate::tf;
use dapumzip_core::util::{long, size_text, wide};
use dapumzip_core::{Error, Progress, Res};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::*;
use windows_sys::Win32::System::LibraryLoader::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const fn rgb(r: u32, g: u32, b: u32) -> COLORREF {
    r | g << 8 | b << 16
}
pub const BACK: COLORREF = rgb(32, 32, 32);
pub const FIELD: COLORREF = rgb(43, 43, 43);
pub const TEXT: COLORREF = rgb(232, 232, 232);
pub const DIM: COLORREF = rgb(160, 160, 160);
pub const SEAL: COLORREF = rgb(214, 78, 62);

pub const SS_NOPREFIX: u32 = 0x80;
const SS_NOTIFY: u32 = 0x100;
const SS_EDITCONTROL: u32 = 0x2000;
pub const SS_ENDELLIPSIS: u32 = 0x4000;
pub const SS_PATHELLIPSIS: u32 = 0x8000;

/// 이 번호부터의 글자는 흐리게 그린다.
pub const DIM_ID: i32 = 9000;
/// 확인란의 설명 글은 확인란 번호에 이만큼 더한다.
const LABEL: i32 = 5000;

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(null()) }
}

thread_local! {
    static BRUSHES: RefCell<HashMap<u32, usize>> = RefCell::default();
    static FONTS: RefCell<HashMap<(u32, i32, bool, bool), usize>> = RefCell::default();
}

pub fn brush(c: COLORREF) -> HBRUSH {
    BRUSHES.with_borrow_mut(|m| *m.entry(c).or_insert_with(|| unsafe { CreateSolidBrush(c) as usize })) as HBRUSH
}

pub fn font(dpi: u32, size: i32, bold: bool) -> HFONT {
    FONTS.with_borrow_mut(|m| {
        *m.entry((dpi, size, bold, english())).or_insert_with(|| unsafe {
            let face = wide(t("맑은 고딕", "Segoe UI"));
            let h = -(size * dpi as i32 / 72);
            CreateFontW(h, 0, 0, 0, if bold { 700 } else { 400 }, 0, 0, 0, 1, 0, 0, 5, 0, face.as_ptr()) as usize
        })
    }) as HFONT
}

pub fn dpi(h: HWND) -> u32 {
    unsafe {
        match if h.is_null() { 0 } else { GetDpiForWindow(h) } {
            0 => GetDpiForSystem(),
            d => d,
        }
    }
}

/// 프로그램 전체를 어두운 색으로. 메뉴와 스크롤 막대는 uxtheme 의 이름 없는 함수로만 바꿀 수 있다.
pub fn init() {
    dapumzip_core::util::full_speed();
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let c = INITCOMMONCONTROLSEX { dwSize: 8, dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES };
        InitCommonControlsEx(&c);
        let ux = LoadLibraryExW(wide("uxtheme.dll").as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if !ux.is_null() {
            if let Some(f) = GetProcAddress(ux, 135 as _) {
                let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                set(2);
            }
        }
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(dialog_proc),
            hInstance: instance(),
            hIcon: icon(1, 32),
            hIconSm: icon(1, 16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: brush(BACK),
            lpszClassName: DIALOG.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&class);
    }
}

pub fn icon(id: usize, size: i32) -> HICON {
    unsafe { LoadImageW(instance(), id as _, IMAGE_ICON, size, size, LR_SHARED) as HICON }
}

pub fn dark_title(h: HWND) {
    let on: i32 = 1;
    unsafe { DwmSetWindowAttribute(h, 20, &on as *const _ as _, 4) };
}

pub fn theme(h: HWND, name: &str) {
    unsafe { SetWindowTheme(h, wide(name).as_ptr(), null()) };
}

pub fn text_of(h: HWND) -> String {
    unsafe {
        let mut b = vec![0u16; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32);
        String::from_utf16_lossy(&b[..n as usize])
    }
}

pub fn set_text(h: HWND, s: &str) {
    unsafe { SetWindowTextW(h, wide(s).as_ptr()) };
}

/// 자식 컨트롤 하나. 자리는 96dpi 기준.
#[allow(clippy::too_many_arguments)]
pub fn child(parent: HWND, class: &str, text: &str, style: u32, ex: u32, id: i32, r: [i32; 4], size: i32) -> HWND {
    unsafe {
        let d = dpi(parent) as i32;
        let s = |v: i32| v * d / 96;
        let h = CreateWindowExW(
            ex,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            s(r[0]), s(r[1]), s(r[2]), s(r[3]),
            parent,
            id as isize as HMENU,
            instance(),
            null(),
        );
        SendMessageW(h, WM_SETFONT, font(d as u32, size, false) as usize, 1);
        h
    }
}

/// `WM_CTLCOLOR…` 공통 처리.
pub fn color(msg: u32, dc: HDC, ctl: HWND) -> Option<LRESULT> {
    unsafe {
        let (fg, bg) = match msg {
            WM_CTLCOLORSTATIC if GetDlgCtrlID(ctl) >= DIM_ID => (DIM, BACK),
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG => (TEXT, BACK),
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => (TEXT, FIELD),
            _ => return None,
        };
        SetTextColor(dc, fg);
        SetBkColor(dc, bg);
        Some(brush(bg) as LRESULT)
    }
}

const DIALOG: [u16; 15] = {
    let s = b"DapumZipDialog\0";
    let mut w = [0u16; 15];
    let mut i = 0;
    while i < 15 {
        w[i] = s[i] as u16;
        i += 1;
    }
    w
};

unsafe extern "system" fn dialog_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = color(msg, wp as HDC, lp as HWND) {
        return r;
    }
    let pressed = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Cell<i32>;
    match msg {
        WM_COMMAND if !pressed.is_null() => {
            let (id, code) = ((wp & 0xFFFF) as i32, (wp >> 16) as u32);
            if id >= LABEL && id < DIM_ID {
                // 설명 글을 눌러도 확인란이 바뀐다.
                let c = GetDlgItem(h, id - LABEL);
                if code == STN_CLICKED && !c.is_null() {
                    SendMessageW(c, BM_CLICK, 0, 0);
                }
            } else if code == 0 || code == CBN_SELCHANGE {
                (*pressed).set(id);
            }
            0
        }
        WM_CLOSE if !pressed.is_null() => {
            (*pressed).set(IDCANCEL);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 어두운 대화 상자. 줄을 차례로 쌓고 [`Dialog::wait`] 로 누른 것을 받는다.
pub struct Dialog {
    pub hwnd: HWND,
    owner: HWND,
    pressed: Box<Cell<i32>>,
    width: i32,
    y: i32,
    first: Cell<HWND>,
}

const PAD: i32 = 20;
pub const OK: i32 = IDOK;
pub const CANCEL: i32 = IDCANCEL;

impl Dialog {
    pub fn new(owner: HWND, title: &str, width: i32) -> Dialog {
        unsafe {
            let hwnd = CreateWindowExW(
                if owner.is_null() { WS_EX_APPWINDOW } else { WS_EX_DLGMODALFRAME },
                DIALOG.as_ptr(),
                wide(title).as_ptr(),
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
                CW_USEDEFAULT, 0, 10, 10,
                owner,
                null_mut(),
                instance(),
                null(),
            );
            let pressed = Box::new(Cell::new(0));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*pressed as *const Cell<i32> as isize);
            dark_title(hwnd);
            Dialog { hwnd, owner, pressed, width, y: PAD, first: Cell::new(null_mut()) }
        }
    }

    fn inner(&self) -> i32 {
        self.width - PAD * 2
    }

    /// 글을 놓고 필요한 만큼 높이를 잡는다.
    pub fn text(&mut self, s: &str, dim: bool) -> HWND {
        let size = if dim { 9 } else { 10 };
        let h = self.height(s, size);
        let id = if dim { DIM_ID } else { -1 };
        let c = child(self.hwnd, "STATIC", s, SS_NOPREFIX | SS_EDITCONTROL, 0, id, [PAD, self.y, self.inner(), h], size);
        self.y += h + 8;
        c
    }

    /// 입력란 아래에 붙는 흐린 안내. 입력란과 왼쪽 끝을 맞춘다.
    pub fn hint(&mut self, s: &str) {
        let x = PAD + 96;
        child(self.hwnd, "STATIC", s, SS_NOPREFIX | SS_EDITCONTROL, 0, DIM_ID, [x, self.y, self.width - PAD - x, 34], 9);
        self.y += 42;
    }

    fn height(&self, s: &str, size: i32) -> i32 {
        unsafe {
            let d = dpi(self.hwnd) as i32;
            let dc = GetDC(self.hwnd);
            let old = SelectObject(dc, font(d as u32, size, false) as _);
            let mut r = RECT { left: 0, top: 0, right: self.inner() * d / 96, bottom: 0 };
            DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL);
            SelectObject(dc, old);
            ReleaseDC(self.hwnd, dc);
            r.bottom * 96 / d + 3
        }
    }

    fn label(&self, s: &str) -> i32 {
        const W: i32 = 96;
        child(self.hwnd, "STATIC", s, SS_NOPREFIX, 0, -1, [PAD, self.y + 5, W, 22], 10);
        PAD + W
    }

    /// 이름표가 붙은 입력란. `button` 이 있으면 오른쪽에 단추를 둔다.
    pub fn edit(&mut self, label: &str, value: &str, secret: bool, button: Option<(&str, i32)>) -> HWND {
        let x = self.label(label);
        let w = self.width - PAD - x - if button.is_some() { 84 } else { 0 };
        let style = WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32 | if secret { ES_PASSWORD as u32 } else { 0 };
        let c = child(self.hwnd, "EDIT", value, style, 0, 700 + self.y, [x, self.y + 2, w, 23], 10);
        theme(c, "DarkMode_CFD");
        if let Some((t, id)) = button {
            self.button(t, id, [x + w + 8, self.y, 76, 28], false);
        }
        self.focus(c);
        self.y += 36;
        c
    }

    pub fn combo(&mut self, label: &str, items: &[&str], at: usize, id: i32) -> HWND {
        let x = self.label(label);
        let style = WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32;
        let c = child(self.hwnd, "COMBOBOX", "", style, 0, id, [x, self.y, self.width - PAD - x, 240], 10);
        theme(c, "DarkMode_CFD");
        unsafe {
            for i in items {
                SendMessageW(c, CB_ADDSTRING, 0, wide(i).as_ptr() as isize);
            }
            SendMessageW(c, CB_SETCURSEL, at, 0);
        }
        self.y += 36;
        c
    }

    /// 어두운 색에서는 확인란의 글이 검게 나오므로 글을 따로 놓는다.
    pub fn check(&mut self, s: &str, on: bool, id: i32) -> HWND {
        let x = PAD + 96;
        let c = child(self.hwnd, "BUTTON", s, WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, id, [x, self.y + 1, 14, 20], 10);
        theme(c, "DarkMode_Explorer");
        child(self.hwnd, "STATIC", s, SS_NOTIFY | SS_NOPREFIX, 0, id + LABEL, [x + 22, self.y, self.width - PAD - x - 22, 22], 10);
        unsafe { SendMessageW(c, BM_SETCHECK, on as usize, 0) };
        self.y += 30;
        c
    }

    pub fn bar(&mut self) -> HWND {
        let c = child(self.hwnd, "msctls_progress32", "", PBS_SMOOTH, 0, -1, [PAD, self.y, self.inner(), 14], 10);
        theme(c, " ");
        unsafe {
            SendMessageW(c, PBM_SETBARCOLOR, 0, SEAL as isize);
            SendMessageW(c, PBM_SETBKCOLOR, 0, rgb(60, 60, 60) as isize);
            SendMessageW(c, PBM_SETRANGE32, 0, 1000);
        }
        self.y += 24;
        c
    }

    fn button(&self, s: &str, id: i32, r: [i32; 4], main: bool) -> HWND {
        let style = WS_TABSTOP | if main { BS_DEFPUSHBUTTON as u32 } else { 0 };
        let b = child(self.hwnd, "BUTTON", s, style, 0, id, r, 10);
        theme(b, "DarkMode_Explorer");
        b
    }

    fn focus(&self, h: HWND) {
        if self.first.get().is_null() {
            self.first.set(h);
        }
    }

    /// 아래 단추들을 놓고 창을 보인다. 첫째가 기본 단추.
    pub fn show(&mut self, buttons: &[(&str, i32)]) {
        let widths: Vec<i32> = buttons.iter().map(|(s, _)| (s.chars().count() as i32 * if english() { 8 } else { 14 } + 32).max(88)).collect();
        let mut x = self.width - PAD - widths.iter().sum::<i32>() - 8 * (buttons.len() as i32 - 1);
        self.y += 8;
        for (i, ((s, id), w)) in buttons.iter().zip(&widths).enumerate() {
            let b = self.button(s, *id, [x, self.y, *w, 32], i == 0);
            self.focus(b);
            x += w + 8;
        }
        self.y += 32 + PAD - 4;
        unsafe {
            let d = dpi(self.hwnd) as i32;
            let mut r = RECT { left: 0, top: 0, right: self.width * d / 96, bottom: self.y * d / 96 };
            AdjustWindowRectExForDpi(&mut r, GetWindowLongW(self.hwnd, GWL_STYLE) as u32, 0, 0, d as u32);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            let mut area: RECT = std::mem::zeroed();
            if self.owner.is_null() || IsIconic(self.owner) != 0 {
                SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut area as *mut _ as _, 0);
            } else {
                GetWindowRect(self.owner, &mut area);
            }
            let x = area.left + (area.right - area.left - w) / 2;
            let y = area.top + (area.bottom - area.top - h) / 2;
            // 화면 밖으로 나가지 않게 한다. 위나 왼쪽에 놓인 모니터는 좌표가 음수다.
            let mut m: MONITORINFO = std::mem::zeroed();
            m.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST), &mut m);
            let (x, y) = (x.min(m.rcWork.right - w).max(m.rcWork.left), y.min(m.rcWork.bottom - h).max(m.rcWork.top));
            SetWindowPos(self.hwnd, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
            if !self.owner.is_null() {
                EnableWindow(self.owner, 0);
            }
            ShowWindow(self.hwnd, SW_SHOW);
            if self.owner.is_null() {
                SetForegroundWindow(self.hwnd);
            }
            SetFocus(self.first.get());
        }
    }

    pub fn take(&self) -> i32 {
        self.pressed.replace(0)
    }

    /// 단추나 고르기 상자가 눌릴 때까지 기다려 그 번호를 돌려준다.
    pub fn wait(&self) -> i32 {
        unsafe {
            loop {
                let id = self.take();
                if id != 0 {
                    return id;
                }
                let mut m: MSG = std::mem::zeroed();
                if GetMessageW(&mut m, null_mut(), 0, 0) <= 0 {
                    PostQuitMessage(m.wParam as i32);
                    return CANCEL;
                }
                if IsDialogMessageW(self.hwnd, &m) == 0 {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
            }
        }
    }
}

impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            // 주인 창을 먼저 살려야 다른 프로그램이 앞으로 나오지 않는다.
            if !self.owner.is_null() {
                EnableWindow(self.owner, 1);
            }
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            DestroyWindow(self.hwnd);
        }
    }
}

pub fn checked(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) == 1 }
}

pub fn chosen(h: HWND) -> usize {
    unsafe { SendMessageW(h, CB_GETCURSEL, 0, 0).max(0) as usize }
}

/// 묻고 고른 것의 순서를 돌려준다. 닫으면 `None`.
pub fn ask(owner: HWND, title: &str, text: &str, buttons: &[&str]) -> Option<usize> {
    let mut d = Dialog::new(owner, title, 460);
    d.text(text, false);
    let list: Vec<(&str, i32)> = buttons.iter().enumerate().map(|(i, s)| (*s, 100 + i as i32)).collect();
    d.show(&list);
    match d.wait() {
        OK => Some(0),
        i if i >= 100 => Some(i as usize - 100),
        _ => None,
    }
}

pub fn tell(owner: HWND, title: &str, text: &str) {
    ask(owner, title, text, &[t("확인", "OK")]);
}

/// 여러 줄을 알릴 때 — 너무 길면 줄인다.
pub fn tell_list(owner: HWND, title: &str, head: &str, lines: &[String]) {
    let mut s = head.to_string();
    for l in lines.iter().take(12) {
        s += &format!("\r\n· {l}");
    }
    if lines.len() > 12 {
        s += &tf!("\r\n… 그 밖에 {}개", "\r\n… and {} more", lines.len() - 12);
    }
    tell(owner, title, &s);
}

pub fn ask_password(owner: HWND, name: &str, wrong: bool) -> Option<String> {
    let mut d = Dialog::new(owner, t("암호", "Password"), 440);
    let head = if wrong { t("암호가 맞지 않습니다. 다시 넣어 주세요.", "Wrong password. Please try again.") } else { t("암호가 걸린 압축입니다.", "This archive is protected by a password.") };
    d.text(&format!("{head}\r\n{name}"), false);
    let e = d.edit(t("암호", "Password"), "", true, None);
    d.show(&[(t("확인", "OK"), OK), (t("취소", "Cancel"), CANCEL)]);
    loop {
        match d.wait() {
            OK => {
                let s = text_of(e);
                if !s.is_empty() {
                    return Some(s);
                }
            }
            CANCEL => return None,
            _ => {}
        }
    }
}

/// 오래 걸리는 일을 다른 스레드에서 돌리며 진행 창을 보인다. 금방 끝나면 창은 뜨지 않는다.
pub fn job<T: Send>(owner: HWND, title: &str, f: impl FnOnce(&Progress) -> Res<T> + Send) -> Res<T> {
    run_job(owner, title, false, f)
}

/// 다른 프로그램을 쓰는 동안 뒤에서 하는 일. 창을 띄워 방해하지 않는다.
pub fn quiet_job<T: Send>(owner: HWND, f: impl FnOnce(&Progress) -> Res<T> + Send) -> Res<T> {
    run_job(owner, "", true, f)
}

fn run_job<T: Send>(owner: HWND, title: &str, quiet: bool, f: impl FnOnce(&Progress) -> Res<T> + Send) -> Res<T> {
    let prog = Progress::default();
    let start = Instant::now();
    if !owner.is_null() {
        unsafe { EnableWindow(owner, 0) };
    }
    let result = std::thread::scope(|s| {
        let work = s.spawn(|| f(&prog));
        let mut view: Option<(Dialog, HWND, HWND, HWND)> = None;
        let mut quit = None;
        let mut drawn = Instant::now();
        while !work.is_finished() {
            unsafe {
                let mut m: MSG = std::mem::zeroed();
                MsgWaitForMultipleObjects(0, null(), 0, 30, QS_ALLINPUT);
                while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    if m.message == WM_QUIT {
                        quit = Some(m.wParam as i32);
                        prog.cancel.store(true, Ordering::Relaxed);
                        continue;
                    }
                    if view.as_ref().is_none_or(|v| IsDialogMessageW(v.0.hwnd, &m) == 0) {
                        TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                }
            }
            if !quiet && view.is_none() && start.elapsed() > Duration::from_millis(400) {
                let mut d = Dialog::new(owner, title, 460);
                let name = d.text(" ", false);
                let bar = d.bar();
                let info = d.text(" ", true);
                d.show(&[(t("취소", "Cancel"), CANCEL)]);
                view = Some((d, name, bar, info));
            }
            if let Some((d, name, bar, info)) = &view {
                if d.take() == CANCEL {
                    prog.cancel.store(true, Ordering::Relaxed);
                    set_text(*info, t("멈추는 중입니다…", "Stopping…"));
                } else if drawn.elapsed() > Duration::from_millis(100) && !prog.cancel.load(Ordering::Relaxed) {
                    drawn = Instant::now();
                    let (done, total) = (prog.done.load(Ordering::Relaxed), prog.total.load(Ordering::Relaxed));
                    let part = if total > 0 { (done as f64 / total as f64).min(1.0) } else { 0.0 };
                    unsafe { SendMessageW(*bar, PBM_SETPOS, (part * 1000.0) as usize, 0) };
                    let n = prog.name();
                    set_text(*name, n.rsplit('/').next().unwrap_or(""));
                    set_text(d.hwnd, &format!("{}% {title}", (part * 100.0) as u32));
                    let mut s = if total > 100 { format!("{} / {}", size_text(done.min(total)), size_text(total)) } else { String::new() };
                    let t = start.elapsed().as_secs_f64();
                    if t > 2.0 && part > 0.02 {
                        let left = (t / part - t).ceil() as u64;
                        s += &if left >= 60 { tf!("   남은 시간 약 {}분 {}초", "   about {} min {} s left", left / 60, left % 60) } else { tf!("   남은 시간 약 {left}초", "   about {left} s left") };
                    }
                    set_text(*info, s.trim_start());
                }
            }
        }
        if let Some(code) = quit {
            unsafe { PostQuitMessage(code) };
        }
        drop(view);
        work.join().unwrap_or_else(|_| Err(Error::Bad(t("프로그램 안에서 오류가 났습니다", "An error occurred inside the program").into())))
    });
    if !owner.is_null() {
        unsafe { EnableWindow(owner, 1) };
    }
    result
}

/// COM 개체의 n 번째 함수를 부른다. 파일 고르기 창에만 쓴다.
macro_rules! call {
    ($o:expr, $n:expr $(, $a:expr => $t:ty)*) => {{
        let o = $o as *mut *mut *const c_void;
        let f: unsafe extern "system" fn(*mut c_void $(, $t)*) -> i32 = std::mem::transmute(*(*o).add($n));
        f(o as *mut c_void $(, $a)*)
    }};
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Archive,
    Files,
    Folder,
}

/// 파일이나 폴더를 고르는 윈도 기본 창.
pub fn pick(owner: HWND, what: Pick, title: &str, start: Option<&Path>) -> Vec<PathBuf> {
    const CLSID: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
    const IID: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
    const ITEM: GUID = GUID::from_u128(0x43826d1e_e718_42ee_bc55_a1e261c37bfe);
    let mut out = Vec::new();
    unsafe {
        let mut d: *mut c_void = null_mut();
        if CoCreateInstance(&CLSID, null_mut(), CLSCTX_INPROC_SERVER, &IID, &mut d) < 0 {
            return out;
        }
        let mut o = 0u32;
        call!(d, 10, &mut o => *mut u32);
        // 실제 파일만, 폴더 고르기, 여럿 고르기, 바로 가기는 그 자체로.
        o |= 0x40 | if what == Pick::Folder { 0x20 } else { 0 } | if what == Pick::Archive { 0 } else { 0x200 };
        call!(d, 9, o => u32);
        call!(d, 17, wide(title).as_ptr() => *const u16);
        let names = [wide(t("압축 파일", "Archives")), wide(ARCHIVES), wide(t("모든 파일", "All files")), wide("*.*")];
        let spec = [names[0].as_ptr(), names[1].as_ptr(), names[2].as_ptr(), names[3].as_ptr()];
        if what == Pick::Archive {
            call!(d, 4, 2 => u32, spec.as_ptr() => *const *const u16);
        }
        if let Some(p) = start {
            let mut item: *mut c_void = null_mut();
            if SHCreateItemFromParsingName(wide(p).as_ptr(), null_mut(), &ITEM, &mut item) >= 0 {
                call!(d, 12, item => *mut c_void);
                call!(item, 2);
            }
        }
        if call!(d, 3, owner => HWND) >= 0 {
            let mut all: *mut c_void = null_mut();
            if call!(d, 27, &mut all => *mut *mut c_void) >= 0 {
                let mut n = 0u32;
                call!(all, 7, &mut n => *mut u32);
                for i in 0..n {
                    let mut item: *mut c_void = null_mut();
                    if call!(all, 8, i => u32, &mut item => *mut *mut c_void) < 0 {
                        continue;
                    }
                    let mut s: *mut u16 = null_mut();
                    if call!(item, 5, SIGDN_FILESYSPATH => i32, &mut s => *mut *mut u16) >= 0 {
                        out.push(from_wide(s));
                        CoTaskMemFree(s as _);
                    }
                    call!(item, 2);
                }
                call!(all, 2);
            }
        }
        call!(d, 2);
    }
    out
}

pub const ARCHIVES: &str = "*.zip;*.z01;*.7z;*.rar;*.tar;*.gz;*.tgz;*.bz2;*.tbz2;*.xz;*.txz;*.zst;*.tzst;*.lzh;*.iso;*.cab;*.arj;*.jar;*.001";

pub fn is_archive(p: &Path) -> bool {
    let e = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    !e.is_empty() && ARCHIVES.split(';').any(|a| a[2..] == e)
}

pub unsafe fn from_wide(p: *const u16) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, n)).into()
}

/// 탐색기에서 열듯이 연다.
pub fn open(owner: HWND, p: &Path) -> bool {
    let w = wide(p);
    unsafe { ShellExecuteW(owner, null(), w.as_ptr(), null(), null(), SW_SHOWNORMAL) as isize > 32 }
}

/// 탐색기에서 그 파일을 고른 채로 폴더를 연다.
pub fn reveal(p: &Path) {
    let mut a = std::ffi::OsString::from("/select,");
    a.push("\"");
    a.push(p);
    a.push("\"");
    let w = wide(&a);
    unsafe { ShellExecuteW(null_mut(), null(), wide("explorer.exe").as_ptr(), w.as_ptr(), null(), SW_SHOWNORMAL) };
}

pub fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(long(p)).is_ok()
}

pub fn show_password(edits: &[HWND], show: bool) {
    for &e in edits {
        unsafe {
            SendMessageW(e, EM_SETPASSWORDCHAR, if show { 0 } else { '●' as usize }, 0);
            InvalidateRect(e, null(), 1);
        }
    }
}
