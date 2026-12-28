//! 본 창 — 압축 안의 목록을 보고, 풀고, 넣고, 안의 파일을 바로 고친다.
//!
//! 상태를 빌린 채로 창 함수를 부르면 그 안에서 다시 상태를 빌리게 되므로,
//! 언제나 필요한 것만 꺼내 놓고 빌린 것을 돌려준 다음 창을 건드린다.

use crate::lang::{self, english, many, t};
use crate::ops::{self, file_name, plain, Shared};
use crate::watch::{self, Opened, Session};
use crate::{about, menu, tf, ui, update};
use dapumzip_core::util::{size_text, time_text, wide};
use dapumzip_core::{extract, write, Error, Item};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const OPEN: i32 = 101;
const NEW: i32 = 102;
const ALL: i32 = 103;
const SOME: i32 = 104;
const ADD: i32 = 105;
const REMOVE: i32 = 106;
const MORE: i32 = 107;
const UP: i32 = 108;
const LIST: i32 = 109;
const PATH: i32 = 110;
const STATUS: i32 = ui::DIM_ID + 1;
const COPIES: i32 = 120;
const REGISTER: i32 = 121;
const DEFAULT: i32 = 122;
const ABOUT: i32 = 123;
const VIEW: i32 = 124;
const PICK_FILES: i32 = 125;
const PICK_FOLDER: i32 = 126;
const LANGUAGE: i32 = 127;
/// 창이 다 뜬 뒤에 명령줄의 파일을 연다.
const WM_START: u32 = WM_APP + 1;
/// 하루 한 번 하는 새 버전 확인이 끝났다.
const WM_NEWS: u32 = WM_APP + 2;
const KIT: update::App = update::App { text: include_str!("../../release/app.txt"), key: include_str!("../../release/key.pub"), version: env!("CARGO_PKG_VERSION") };

/// 목록의 한 줄.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Folder { name: String, size: u64, count: usize },
    File(usize),
    Recent(PathBuf),
}

#[derive(Default)]
struct State {
    archive: Option<Shared>,
    path: PathBuf,
    items: Arc<Vec<Item>>,
    read_only: Option<&'static str>,
    password: Option<String>,
    /// 보고 있는 폴더. 맨 위면 빈 글.
    folder: String,
    rows: Vec<Row>,
    sort: (usize, bool),
    session: Option<Session>,
    opened: Vec<Opened>,
    icons: HashMap<String, i32>,
    start: Vec<PathBuf>,
    /// 오늘 알아낸 새 버전. 제목 표시줄에 보인다.
    news: Option<update::Release>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// 고친 파일을 넣는 중인지, 그동안 닫기를 눌렀는지. 눌렀으면 다 넣은 뒤에 닫는다.
    static SAVING: Cell<(bool, bool)> = const { Cell::new((false, false)) };
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    STATE.with_borrow_mut(f)
}

fn item(h: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(h, id) }
}

fn status(h: HWND, s: &str) {
    ui::set_text(item(h, STATUS), s);
}

/// 폴더 하나 안에 보일 줄을 만든다. 폴더 항목이 따로 없는 압축도 폴더를 보여 준다.
fn build_rows(items: &[Item], folder: &str, sort: (usize, bool)) -> Vec<Row> {
    let mut folders: HashMap<&str, (u64, usize)> = HashMap::new();
    let mut files = Vec::new();
    for (i, it) in items.iter().enumerate() {
        let rest = if folder.is_empty() {
            &it.name[..]
        } else {
            match it.name.strip_prefix(folder).and_then(|r| r.strip_prefix('/')) {
                Some(r) => r,
                None => continue,
            }
        };
        match rest.split_once('/') {
            Some((top, _)) => {
                let f = folders.entry(top).or_default();
                f.0 += it.size;
                f.1 += !it.dir as usize;
            }
            None if it.dir => {
                folders.entry(rest).or_default();
            }
            None => files.push(i),
        }
    }
    let mut dirs: Vec<Row> = folders
        .into_iter()
        .map(|(n, (size, count))| Row::Folder { name: n.to_string(), size, count })
        .collect();
    let (col, down) = sort;
    let turn = |o: std::cmp::Ordering| if down { o.reverse() } else { o };
    dirs.sort_by(|a, b| match (a, b) {
        (Row::Folder { name: a, size: x, .. }, Row::Folder { name: b, size: y, .. }) => {
            let by_name = natural(a, b);
            if col == 1 { turn(x.cmp(y)).then(by_name) } else if col == 0 { turn(by_name) } else { by_name }
        }
        _ => std::cmp::Ordering::Equal,
    });
    files.sort_by(|&a, &b| {
        let (a, b) = (&items[a], &items[b]);
        let by_name = natural(&a.name, &b.name);
        match col {
            1 => turn(a.size.cmp(&b.size)).then(by_name),
            2 => turn(a.packed.cmp(&b.packed)).then(by_name),
            3 => turn(a.modified.cmp(&b.modified)).then(by_name),
            _ => turn(by_name),
        }
    });
    dirs.extend(files.into_iter().map(Row::File));
    dirs
}

/// 탐색기처럼 「2화」를 「10화」보다 앞에 둔다.
fn natural(a: &str, b: &str) -> std::cmp::Ordering {
    unsafe { StrCmpLogicalW(wide(a).as_ptr(), wide(b).as_ptr()) }.cmp(&0)
}

fn recent_file() -> PathBuf {
    watch::data_dir().join("최근.txt")
}

fn recent() -> Vec<PathBuf> {
    std::fs::read_to_string(recent_file())
        .unwrap_or_default()
        .lines()
        .map(PathBuf::from)
        .filter(|p| ui::exists(p))
        .collect()
}

fn remember(p: &Path) {
    let mut all = recent();
    all.retain(|x| x != p);
    all.insert(0, p.to_path_buf());
    all.truncate(15);
    let text: Vec<String> = all.iter().map(|p| p.display().to_string()).collect();
    let _ = std::fs::create_dir_all(watch::data_dir());
    let _ = std::fs::write(recent_file(), text.join("\n"));
}

pub fn run(start: Vec<PathBuf>) {
    ui::init();
    unsafe {
        let class = wide("DapumZipMain");
        let c = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: ui::instance(),
            hIcon: ui::icon(1, 32),
            hIconSm: ui::icon(1, 16),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: ui::brush(ui::BACK),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&c);
        let d = ui::dpi(null_mut()) as i32;
        let h = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(t("다품집", "DapumZip")).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT, 0, 860 * d / 96, 560 * d / 96,
            null_mut(),
            null_mut(),
            ui::instance(),
            null(),
        );
        ui::dark_title(h);
        build(h);
        with(|s| s.start = start);
        refresh(h);
        ShowWindow(h, SW_SHOWDEFAULT);
        SetFocus(item(h, LIST));
        PostMessageW(h, WM_START, 0, 0);
        KIT.clean();
        if load_update().due(std::env::var_os("DAPUMZIP_DATA").is_some()) {
            about::daily(KIT, h, WM_NEWS);
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(h, &m) == 0 {
                TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }
}

/// 한국어, 영어, 번호, 너비.
const BUTTONS: [(&str, &str, i32, i32); 7] = [
    ("열기", "Open", OPEN, 72),
    ("새로 압축", "New archive", NEW, 96),
    ("모두 풀기", "Extract all", ALL, 96),
    ("선택한 것 풀기", "Extract selected", SOME, 124),
    ("파일 추가", "Add files", ADD, 96),
    ("지우기", "Delete", REMOVE, 76),
    ("⋯", "⋯", MORE, 40),
];

const UP_TEXT: (&str, &str) = ("↑ 위로", "↑ Up");

fn build(h: HWND) {
    for (ko, en, id, _) in BUTTONS {
        let b = ui::child(h, "BUTTON", t(ko, en), WS_TABSTOP, 0, id, [0; 4], 10);
        ui::theme(b, "DarkMode_Explorer");
    }
    let b = ui::child(h, "BUTTON", t(UP_TEXT.0, UP_TEXT.1), WS_TABSTOP, 0, UP, [0; 4], 9);
    ui::theme(b, "DarkMode_Explorer");
    ui::child(h, "STATIC", "", ui::SS_NOPREFIX | ui::SS_PATHELLIPSIS, 0, PATH, [0; 4], 10);
    ui::child(h, "STATIC", "", ui::SS_NOPREFIX | ui::SS_ENDELLIPSIS, 0, STATUS, [0; 4], 9);
    let style = WS_TABSTOP | LVS_REPORT | LVS_OWNERDATA | LVS_SHOWSELALWAYS | LVS_SHAREIMAGELISTS;
    let l = ui::child(h, "SysListView32", "", style, 0, LIST, [0; 4], 10);
    ui::theme(l, "DarkMode_Explorer");
    unsafe {
        let ex = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
        SendMessageW(l, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, ex as isize);
        SendMessageW(l, LVM_SETBKCOLOR, 0, ui::BACK as isize);
        SendMessageW(l, LVM_SETTEXTBKCOLOR, 0, ui::BACK as isize);
        SendMessageW(l, LVM_SETTEXTCOLOR, 0, ui::TEXT as isize);
        let head = SendMessageW(l, LVM_GETHEADER, 0, 0) as HWND;
        ui::theme(head, "DarkMode_ItemsView");
        SetWindowSubclass(l, Some(list_proc), 1, 0);
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let flags = SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX | SHGFI_SMALLICON;
        let images = SHGetFileInfoW(wide("a").as_ptr(), FILE_ATTRIBUTE_NORMAL, &mut info, size_of::<SHFILEINFOW>() as u32, flags);
        SendMessageW(l, LVM_SETIMAGELIST, LVSIL_SMALL as usize, images as isize);
        DragAcceptFiles(h, 1);
    }
}

/// 머리글의 글자색은 테마가 정해 주지 않아 직접 칠한다.
unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    if msg == WM_NOTIFY && (*(lp as *const NMHDR)).code == NM_CUSTOMDRAW {
        let d = &*(lp as *const NMCUSTOMDRAW);
        if d.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW as LRESULT;
        }
        if d.dwDrawStage == CDDS_ITEMPREPAINT {
            SetTextColor(d.hdc, ui::DIM);
            return CDRF_DODEFAULT as LRESULT;
        }
    }
    DefSubclassProc(h, msg, wp, lp)
}

fn layout(h: HWND) {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(h, &mut r);
        let d = ui::dpi(h) as i32;
        let s = |v: i32| v * d / 96;
        let put = |id: i32, x: i32, y: i32, w: i32, t: i32| {
            SetWindowPos(item(h, id), null_mut(), x, y, w.max(0), t.max(0), SWP_NOZORDER | SWP_NOACTIVATE);
        };
        let mut x = s(12);
        for (_, _, id, w) in BUTTONS {
            if id == ALL {
                x += s(12);
            }
            let at = if id == MORE { x.max(r.right - s(12 + w)) } else { x };
            put(id, at, s(12), s(w), s(32));
            x += s(w + 6);
        }
        put(UP, s(12), s(54), s(64), s(26));
        put(PATH, s(86), s(58), r.right - s(98), s(22));
        put(LIST, s(8), s(88), r.right - s(8), r.bottom - s(88 + 30));
        put(STATUS, s(12), r.bottom - s(24), r.right - s(24), s(20));
        columns(h);
    }
}

fn columns(h: HWND) {
    let l = item(h, LIST);
    let started = with(|s| s.archive.is_some());
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(l, &mut r);
        let d = ui::dpi(h) as i32;
        let s = |v: i32| v * d / 96;
        while SendMessageW(l, LVM_DELETECOLUMN, 0, 0) != 0 {}
        let cols: &[(&str, i32)] = if started {
            &[(t("이름", "Name"), 0), (t("크기", "Size"), 100), (t("압축된 크기", "Packed size"), 100), (t("고친 날짜", "Modified"), 150)]
        } else {
            &[(t("최근에 연 압축", "Recent archives"), 0), (t("위치", "Location"), 420)]
        };
        let rest = (r.right - cols.iter().map(|c| s(c.1)).sum::<i32>() - s(18)).max(s(160));
        for (i, (name, w)) in cols.iter().enumerate() {
            let mut text = wide(name);
            let c = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_FMT,
                fmt: if started && i > 0 { LVCFMT_RIGHT } else { LVCFMT_LEFT },
                cx: if *w == 0 { rest } else { s(*w) },
                pszText: text.as_mut_ptr(),
                ..std::mem::zeroed()
            };
            SendMessageW(l, LVM_INSERTCOLUMNW, i, &c as *const _ as isize);
        }
    }
}

/// 상태를 보고 목록과 단추를 다시 그린다.
fn refresh(h: HWND) {
    let recents = recent();
    let (count, path, open, writable, deep, line) = with(|s| {
        let open = s.archive.is_some();
        s.rows = if open {
            build_rows(&s.items, &s.folder, s.sort)
        } else {
            recents.into_iter().map(Row::Recent).collect()
        };
        let line = if open {
            let files = s.items.iter().filter(|i| !i.dir).count();
            let total: u64 = s.items.iter().map(|i| i.size).sum();
            let lock = if s.items.iter().any(|i| i.encrypted) { t(" · 암호 걸림", " · password protected") } else { "" };
            let why = s.read_only.map(|w| format!(" · {w}")).unwrap_or_default();
            if english() {
                format!("{} · {} total{lock}{why}", many(files, "file"), size_text(total))
            } else {
                format!("파일 {files}개 · 푼 크기 {}{lock}{why}", size_text(total))
            }
        } else {
            t("압축 파일을 여기에 끌어다 놓으면 열리고, 다른 파일을 놓으면 새로 압축합니다.", "Drop an archive here to open it, or drop other files to compress them.").into()
        };
        let path = if open {
            if s.folder.is_empty() { file_name(&s.path) } else { format!("{}  ›  {}", file_name(&s.path), s.folder.replace('/', "  ›  ")) }
        } else {
            t("압축 파일을 열거나 새로 만드세요", "Open an archive or create a new one").into()
        };
        (s.rows.len(), path, open, open && s.read_only.is_none(), !s.folder.is_empty(), line)
    });
    title(h);
    ui::set_text(item(h, PATH), &path);
    status(h, &line);
    let l = item(h, LIST);
    let none = LVITEMW { stateMask: LVIS_SELECTED | LVIS_FOCUSED, ..unsafe { std::mem::zeroed() } };
    unsafe {
        SendMessageW(l, LVM_SETITEMSTATE, usize::MAX, &none as *const _ as isize);
        SendMessageW(l, LVM_SETITEMCOUNT, count, 0);
        for (id, on) in [(ALL, open), (ADD, writable), (UP, deep)] {
            EnableWindow(item(h, id), on as i32);
        }
        InvalidateRect(l, null(), 1);
    }
    layout(h);
    selection_changed(h);
}

fn selected(h: HWND) -> Vec<usize> {
    let l = item(h, LIST);
    let mut out = Vec::new();
    let mut i = -1isize;
    loop {
        i = unsafe { SendMessageW(l, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize) };
        if i < 0 {
            return out;
        }
        out.push(i as usize);
    }
}

fn selection_changed(h: HWND) {
    let n = unsafe { SendMessageW(item(h, LIST), LVM_GETSELECTEDCOUNT, 0, 0) };
    let (open, writable) = with(|s| (s.archive.is_some(), s.read_only.is_none()));
    unsafe {
        EnableWindow(item(h, SOME), (open && n > 0) as i32);
        EnableWindow(item(h, REMOVE), (open && writable && n > 0) as i32);
    }
}

fn full(folder: &str, name: &str) -> String {
    if folder.is_empty() { name.to_string() } else { format!("{folder}/{name}") }
}

/// 고른 줄에 드는 항목 번호. 폴더면 그 안의 것까지.
fn chosen_items(h: HWND) -> HashSet<usize> {
    let rows = selected(h);
    with(|s| {
        let mut out = HashSet::new();
        for r in rows.iter().filter_map(|&i| s.rows.get(i)) {
            match r {
                Row::File(i) => {
                    out.insert(*i);
                }
                Row::Folder { name, .. } => {
                    let top = full(&s.folder, name);
                    let inside = format!("{top}/");
                    out.extend(s.items.iter().enumerate().filter(|(_, i)| i.name == top || i.name.starts_with(&inside)).map(|(i, _)| i));
                }
                Row::Recent(_) => {}
            }
        }
        out
    })
}

/// 이미 압축이 열려 있으면 새 창에서 연다. 고치고 있는 파일이 있을 수 있기 때문이다.
fn open_archive(h: HWND, path: &Path) {
    if with(|s| s.archive.is_some()) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(path).spawn();
        }
        return;
    }
    let mut password = None;
    match ops::open(h, path, &mut password) {
        Ok(a) => {
            let path = plain(&a.path);
            remember(&path);
            with(|s| {
                s.read_only = a.why_read_only();
                s.items = Arc::new(a.items.clone());
                s.path = path;
                s.password = password;
                s.folder.clear();
                s.archive = Some(Arc::new(Mutex::new(a)));
            });
            refresh(h);
        }
        Err(e) => ops::failed(h, t("열지 못했습니다", "Could not open"), &e),
    }
}

/// 압축이 바뀐 뒤 목록을 다시 읽는다.
fn reload(h: HWND) {
    with(|s| {
        if let Some(a) = &s.archive {
            if let Ok(a) = a.lock() {
                s.items = Arc::new(a.items.clone());
                s.read_only = a.why_read_only();
            }
        }
        // 보고 있던 폴더가 없어졌으면 위로 올라간다.
        while !s.folder.is_empty() {
            let inside = format!("{}/", s.folder);
            if s.items.iter().any(|i| i.name.starts_with(&inside) || (i.dir && i.name == s.folder)) {
                break;
            }
            s.folder = parent(&s.folder);
        }
    });
    refresh(h);
}

fn parent(folder: &str) -> String {
    folder.rsplit_once('/').map_or(String::new(), |p| p.0.to_string())
}

fn extract(h: HWND, some: bool) {
    let select = if some { Some(chosen_items(h)) } else { None };
    if select.as_ref().is_some_and(HashSet::is_empty) {
        return;
    }
    let Some((a, items, path, folder, mut pw)) =
        with(|s| s.archive.clone().map(|a| (a, s.items.clone(), s.path.clone(), s.folder.clone(), s.password.clone())))
    else {
        return;
    };
    let n = select.as_ref().map_or(items.len(), HashSet::len);
    let what = if some { tf!("선택한 것 {n}개", "Selected items: {n}") } else { file_name(&path) };
    let Some((dest, open)) = ops::ask_dest(h, &path, &what) else { return };
    let mut opt = extract::Options::to(&dest);
    opt.select = select;
    if some {
        opt.strip = folder;
    }
    let ok = ops::extract(h, &a, &items, opt, &mut pw);
    with(|s| s.password = pw);
    if ok {
        status(h, &tf!("{} 에 풀었습니다.", "Extracted to {}", dest.display()));
        if open {
            ui::open(h, &dest);
        }
    }
}

/// 압축을 고친다. 조용히 할 때는 진행 창을 띄우지 않는다.
fn update(h: HWND, remove: &[String], add: &[write::Input], quiet: bool) -> Result<(), Error> {
    let Some((a, path, mut pw)) = with(|s| s.archive.clone().map(|a| (a, s.path.clone(), s.password.clone()))) else {
        return Err(Error::Bad(t("열린 압축이 없습니다", "No archive is open").into()));
    };
    let r = ops::with_password(h, &file_name(&path), &mut pw, |pw| {
        let work = |prog: &dapumzip_core::Progress| {
            a.lock().map_err(|_| Error::Bad(t("압축을 쓸 수 없습니다", "The archive cannot be used").into()))?.update(remove, add, pw, prog)
        };
        if quiet { ui::quiet_job(h, work) } else { ui::job(h, t("압축에 넣는 중", "Adding to the archive"), work) }
    });
    with(|s| s.password = pw);
    reload(h);
    r
}

fn add_files(h: HWND, files: &[PathBuf]) {
    if files.is_empty() {
        return;
    }
    let (folder, items) = with(|s| (s.folder.clone(), s.items.clone()));
    let mut skipped = Vec::new();
    let mut inputs = write::collect(files, &mut skipped);
    for i in &mut inputs {
        i.name = full(&folder, &i.name);
    }
    let old: HashSet<String> = items.iter().filter(|i| !i.dir).map(|i| i.name.to_lowercase()).collect();
    let same = inputs.iter().filter(|i| old.contains(&i.name.to_lowercase())).count();
    if same > 0 {
        let text = tf!("압축 안에 같은 이름의 파일이 {same}개 있습니다. 새 파일로 바꿀까요?", "The archive already has files with the same name ({same}). Replace them with the new ones?");
        if ui::ask(h, t("파일 추가", "Add files"), &text, &[t("바꾸기", "Replace"), t("취소", "Cancel")]) != Some(0) {
            return;
        }
    }
    let n = inputs.iter().filter(|i| !i.dir).count();
    match update(h, &[], &inputs, false) {
        Ok(()) => status(h, &tf!("{n}개를 넣었습니다.", "Files added: {n}")),
        Err(e) => ops::failed(h, t("넣지 못했습니다", "Could not add"), &e),
    }
    if !skipped.is_empty() {
        ui::tell_list(h, t("빠진 파일", "Skipped files"), t("아래는 넣지 못했습니다.", "These could not be added."), &skipped);
    }
}

fn remove(h: HWND) {
    let rows = selected(h);
    let names: Vec<String> = with(|s| {
        if s.read_only.is_some() || s.archive.is_none() {
            return Vec::new();
        }
        rows.iter()
            .filter_map(|&i| match s.rows.get(i)? {
                Row::File(i) => Some(s.items[*i].name.clone()),
                Row::Folder { name, .. } => Some(full(&s.folder, name)),
                Row::Recent(_) => None,
            })
            .collect()
    });
    if names.is_empty() {
        return;
    }
    let first = names[0].rsplit('/').next().unwrap_or("");
    let what = if names.len() == 1 { tf!("「{first}」", "“{first}”") } else { tf!("「{first}」 외 {}개", "“{first}” and {} more", names.len() - 1) };
    let text = tf!("{what}를 압축에서 지웁니다. 휴지통에는 남지 않습니다.", "Delete {what} from the archive? It will not go to the Recycle Bin.");
    if ui::ask(h, t("지우기", "Delete"), &text, &[t("지우기", "Delete"), t("취소", "Cancel")]) == Some(0) {
        match update(h, &names, &[], false) {
            Ok(()) => status(h, &tf!("{}개를 지웠습니다.", "Items deleted: {}", names.len())),
            Err(e) => ops::failed(h, t("지우지 못했습니다", "Could not delete"), &e),
        }
    }
}

fn is_program(name: &str) -> bool {
    let e = name.rsplit('.').next().unwrap_or("").to_lowercase();
    " exe com scr pif bat cmd ps1 psm1 vbs vbe js jse wsf wsh hta chm msi msp msix appx lnk reg inf cpl jar py pyw url iso img vhd vhdx ".contains(&format!(" {e} "))
}

/// 압축 안의 파일을 꺼내 그 파일의 프로그램으로 연다.
fn open_inside(h: HWND, index: usize) {
    let Some((a, name, mut pw, path)) =
        with(|s| Some((s.archive.clone()?, s.items.get(index)?.name.clone(), s.password.clone(), s.path.clone())))
    else {
        return;
    };
    // 이미 열어 고치는 중이면 그 파일을 다시 연다.
    if let Some(f) = with(|s| s.opened.iter().find(|o| o.name == name).map(|o| o.file.clone())) {
        launch(h, &f);
        return;
    }
    let short = name.rsplit('/').next().unwrap_or("").to_string();
    if is_program(&short) {
        let text = tf!("「{short}」은 실행하는 파일입니다. 믿을 수 있는 곳에서 받은 것만 여세요.", "“{short}” is a program. Open it only if you trust where it came from.");
        if ui::ask(h, t("실행할까요?", "Run this file?"), &text, &[t("취소", "Cancel"), t("실행", "Run")]) != Some(1) {
            return;
        }
    }
    let slot = with(|s| {
        if s.session.is_none() {
            s.session = Some(Session::new()?);
        }
        s.session.as_mut().expect("방금 만듦").slot()
    });
    let result = slot.and_then(|dir| {
        ops::with_password(h, &file_name(&path), &mut pw, |pw| {
            ui::job(h, t("꺼내는 중", "Extracting"), |prog| {
                a.lock().map_err(|_| Error::Bad(t("압축을 쓸 수 없습니다", "The archive cannot be used").into()))?.take_out(index, &dir, pw, prog)
            })
        })
    });
    with(|s| s.password = pw);
    match result.and_then(|f| Opened::new(name, f)) {
        Ok(o) => {
            let f = o.file.clone();
            let ro = with(|s| {
                s.opened.push(o);
                s.read_only.is_some()
            });
            unsafe { SetTimer(h, 1, 1000, None) };
            launch(h, &f);
            status(h, &if ro {
                tf!("「{short}」을 열었습니다. 저장하면 「{}」 폴더에 남습니다.", "Opened “{short}”. When you save it, a copy is kept in the “{}” folder.", watch::copies_name())
            } else {
                tf!("「{short}」을 열었습니다. 저장하면 사본을 남기고 압축에 다시 넣습니다.", "Opened “{short}”. When you save it, a copy is kept and the archive is updated.")
            });
        }
        Err(e) => ops::failed(h, t("열지 못했습니다", "Could not open"), &e),
    }
}

fn launch(h: HWND, f: &Path) {
    let f = plain(f);
    // 시험할 때는 정해 준 프로그램으로 연다.
    if let Some(p) = std::env::var_os("DAPUMZIP_OPENER") {
        let _ = std::process::Command::new(p).arg(&f).spawn();
        return;
    }
    if ui::is_archive(&f) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg(&f).spawn();
        }
    } else if !ui::open(h, &f) {
        let w = wide(&f);
        unsafe { ShellExecuteW(h, wide("openas").as_ptr(), w.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    }
}

/// 열어 둔 파일이 저장되었는지 보고, 사본을 남긴 뒤 압축에 넣는다.
fn watch_files(h: HWND, last: bool) {
    let n = with(|s| s.opened.len());
    for i in 0..n {
        let (name, found) = with(|s| (s.opened[i].name.clone(), s.opened[i].check(last)));
        let short = name.rsplit('/').next().unwrap_or("").to_string();
        let copy = match found {
            Ok(Some(c)) => c,
            Ok(None) => match with(|s| (s.opened[i].unsaved.clone(), s.opened[i].retry)) {
                (Some(c), at) if last || at.is_some_and(|t| t <= Instant::now()) => c,
                _ => continue,
            },
            Err(e) => {
                status(h, &tf!("「{short}」의 사본을 남기지 못했습니다 — {e}", "Could not keep a copy of “{short}” — {e}"));
                continue;
            }
        };
        if with(|s| s.read_only.is_some()) {
            status(h, &tf!("고친 「{short}」을 「{}」 폴더에 두었습니다. 이 압축에는 다시 넣을 수 없습니다.", "The edited “{short}” is in the “{}” folder. It cannot be put back into this archive.", watch::copies_name()));
            continue;
        }
        let mut inputs = write::collect(&[copy.clone()], &mut Vec::new());
        let Some(input) = inputs.first_mut() else { continue };
        input.name = name;
        let r = update(h, &[], &inputs, true);
        // 큰 압축을 쉬지 않고 다시 쓰거나 암호를 거듭 묻지 않게 한다.
        let asked = matches!(r, Err(Error::Cancelled | Error::NeedPassword | Error::WrongPassword));
        with(|s| {
            s.opened[i].unsaved = r.is_err().then_some(copy);
            s.opened[i].retry = (!asked).then(|| Instant::now() + Duration::from_secs(5));
        });
        status(h, &match r {
            Ok(()) => tf!("고친 「{short}」을 압축에 다시 넣었습니다({}). 사본도 남겼습니다.", "Put the edited “{short}” back into the archive ({}). A copy was kept too.", time_text(SystemTime::now())),
            Err(_) if asked => tf!("「{short}」의 사본은 남겼지만 압축에는 넣지 않았습니다. 창을 닫을 때 다시 묻습니다.", "Kept a copy of “{short}” but did not add it to the archive. You will be asked again when you close the window."),
            Err(e) => tf!("「{short}」의 사본은 남겼지만 압축에는 넣지 못했습니다. 다시 해 봅니다 — {e}", "Kept a copy of “{short}” but could not add it to the archive. Trying again — {e}"),
        });
    }
}

/// 닫아도 되는지 확인한다. 아직 열린 파일이 있으면 묻는다.
fn may_close(h: HWND) -> bool {
    watch_files(h, true);
    let short = |o: &Opened| o.name.rsplit('/').next().unwrap_or("").to_string();
    let (busy, failed): (Vec<String>, Vec<String>) = with(|s| {
        let f = |t: &dyn Fn(&Opened) -> bool| s.opened.iter().filter(|o| t(o)).map(short).collect();
        (f(&|o| o.in_use()), f(&|o| o.unsaved.is_some()))
    });
    if !busy.is_empty() {
        let text = tf!(
            "「{}」이 다른 프로그램에 아직 열려 있습니다.\r\n지금 닫으면 그 뒤에 저장한 내용은 압축에 들어가지 않습니다. 그 내용은 다품집을 다시 켤 때 「{}」 폴더에 옮겨 둡니다.",
            "Still open in another program: “{}”\r\nIf you close now, anything saved after this will not go into the archive. It will be moved to the “{}” folder the next time DapumZip starts.",
            busy.join(t("」, 「", "”, “")),
            watch::copies_name(),
        );
        if ui::ask(h, t("아직 열려 있습니다", "Still open"), &text, &[t("돌아가기", "Go back"), t("그래도 닫기", "Close anyway")]) != Some(1) {
            return false;
        }
    }
    if !failed.is_empty() {
        let text = tf!(
            "고친 「{}」을 압축에 넣지 못했습니다.\r\n내용은 「{}」 폴더에 있습니다.",
            "Could not put these edited files into the archive: “{}”\r\nThe edits are in the “{}” folder.",
            failed.join(t("」, 「", "”, “")),
            watch::copies_name(),
        );
        if ui::ask(h, t("압축에 넣지 못했습니다", "Could not add to the archive"), &text, &[t("돌아가기", "Go back"), t("사본만 두고 닫기", "Close, keep the copy")]) != Some(1) {
            return false;
        }
    }
    true
}

fn activate(h: HWND, i: usize) {
    let row = with(|s| s.rows.get(i).cloned());
    match row {
        Some(Row::Folder { name, .. }) => {
            with(|s| s.folder = full(&s.folder, &name));
            refresh(h);
        }
        Some(Row::File(i)) => open_inside(h, i),
        Some(Row::Recent(p)) => open_archive(h, &p),
        None => {}
    }
}

fn go_up(h: HWND) {
    let moved = with(|s| {
        let was = !s.folder.is_empty();
        s.folder = parent(&s.folder);
        was
    });
    if moved {
        refresh(h);
    }
}

fn dropped(h: HWND, files: Vec<PathBuf>) {
    let (open, writable) = with(|s| (s.archive.is_some(), s.read_only.is_none()));
    let archive = files.len() == 1 && ui::is_archive(&files[0]);
    if open && writable {
        let n = files.len();
        let what = if n == 1 { tf!("「{}」", "“{}”", file_name(&files[0])) } else { tf!("파일 {n}개", "{n} files") };
        let last = if archive { t("이 압축 열기", "Open this archive") } else { t("따로 압축", "New archive") };
        match ui::ask(h, t("끌어다 놓은 파일", "Dropped files"), &tf!("{what}를 어떻게 할까요?", "What should be done with {what}?"), &[t("지금 압축에 추가", "Add to this archive"), last, t("취소", "Cancel")]) {
            Some(0) => return add_files(h, &files),
            Some(1) => {}
            _ => return,
        }
    }
    if archive {
        open_archive(h, &files[0]);
    } else {
        new_archive(h, &files);
    }
}

fn new_archive(h: HWND, files: &[PathBuf]) {
    if let Some(p) = ops::create(h, files, false) {
        status(h, &tf!("{} 를 만들었습니다.", "Created {}", p.display()));
        ui::reveal(&p);
    }
}

/// 단추 아래에 메뉴를 띄우고 고른 번호를 돌려준다. `under` 가 없으면 마우스 위치.
fn popup(h: HWND, under: Option<i32>, items: &[(&str, i32)]) -> i32 {
    unsafe {
        let m = CreatePopupMenu();
        for (t, id) in items {
            if *id == 0 {
                AppendMenuW(m, MF_SEPARATOR, 0, null());
            } else {
                AppendMenuW(m, MF_STRING, *id as usize, wide(t).as_ptr());
            }
        }
        let mut p: POINT = std::mem::zeroed();
        if let Some(id) = under {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(item(h, id), &mut r);
            p = POINT { x: r.left, y: r.bottom + 2 };
        } else {
            GetCursorPos(&mut p);
        }
        let id = TrackPopupMenu(m, TPM_RETURNCMD | TPM_LEFTALIGN, p.x, p.y, 0, h, null());
        DestroyMenu(m);
        id
    }
}

fn command(h: HWND, id: i32) {
    match id {
        OPEN => {
            if let Some(p) = ui::pick(h, ui::Pick::Archive, t("압축 파일 열기", "Open archive"), None).pop() {
                open_archive(h, &p);
            }
        }
        NEW => {
            let id = popup(h, Some(NEW), &[(t("파일을 골라 압축…", "Choose files…"), PICK_FILES), (t("폴더를 골라 압축…", "Choose a folder…"), PICK_FOLDER)]);
            let what = match id {
                PICK_FILES => ui::Pick::Files,
                PICK_FOLDER => ui::Pick::Folder,
                _ => return,
            };
            new_archive(h, &ui::pick(h, what, t("압축할 것 고르기", "Choose what to compress"), None));
        }
        ALL => extract(h, false),
        SOME => extract(h, true),
        ADD => add_files(h, &ui::pick(h, ui::Pick::Files, t("압축에 넣을 파일", "Files to add"), None)),
        REMOVE => remove(h),
        UP => go_up(h),
        VIEW | IDOK => {
            if let Some(&i) = selected(h).first() {
                activate(h, i);
            }
        }
        MORE => {
            let reg = if menu::registered() { t("오른쪽 클릭 메뉴 해제", "Remove the right-click menu") } else { t("오른쪽 클릭 메뉴 등록", "Add to the right-click menu") };
            let news = load_update();
            let about = news.waiting(&KIT).map_or(t("정보…", "About…").to_string(), |v| tf!("정보 — 새 버전 {v} 있음…", "About — version {v} available…"));
            let copies = tf!("「{}」 폴더 열기", "Open the “{}” folder", watch::copies_name());
            let id = popup(h, Some(MORE), &[
                (&copies, COPIES),
                ("", 0),
                (reg, REGISTER),
                (t("압축 파일을 다품집으로 열기(윈도 설정)…", "Open archives with DapumZip (Windows settings)…"), DEFAULT),
                ("", 0),
                (lang::other().0, LANGUAGE),
                (&about, ABOUT),
            ]);
            if id != 0 {
                command(h, id);
            }
        }
        COPIES => {
            let d = watch::copies_dir();
            let _ = std::fs::create_dir_all(&d);
            ui::open(h, &d);
        }
        REGISTER => {
            if menu::registered() {
                menu::unregister();
                ui::tell(h, t("오른쪽 클릭 메뉴", "Right-click menu"), t("메뉴를 해제했습니다.", "The menu was removed."));
            } else {
                match menu::register() {
                    Ok(()) => ui::tell(h, t("오른쪽 클릭 메뉴", "Right-click menu"), t("등록했습니다. 압축 파일에는 「여기에 풀기」「폴더로 풀기」, 다른 파일과 폴더에는 「zip으로 압축」「나눠서·암호로 압축」이 나옵니다.\r\n다품집 폴더를 옮기면 다시 등록해 주세요.", "Done. Archives now show “Extract here” and “Extract to folder”. Other files and folders show “Compress to zip” and “Compress with split or password”.\r\nIf you move the DapumZip folder, add the menu again.")),
                    Err(e) => ui::tell(h, t("오른쪽 클릭 메뉴", "Right-click menu"), &e),
                }
            }
        }
        DEFAULT => {
            if !menu::registered() {
                ui::tell(h, t("기본 앱", "Default app"), t("먼저 「오른쪽 클릭 메뉴 등록」을 눌러 주세요. 등록해야 윈도 설정의 목록에 다품집이 나옵니다.", "First choose “Add to the right-click menu”. Windows settings will list DapumZip only after that."));
            } else {
                ui::open(h, Path::new("ms-settings:defaultapps?registeredAppUser=DapumZip"));
            }
        }
        LANGUAGE => switch_language(h),
        ABOUT => about_box(h),
        _ => {}
    }
}

/// 새 버전은 일을 막지 않게 제목 표시줄로만 알린다.
fn title(h: HWND) {
    let s = with(|s| {
        let name = if s.archive.is_some() { format!("{} — {}", file_name(&s.path), t("다품집", "DapumZip")) } else { t("다품집", "DapumZip").into() };
        match &s.news {
            Some(r) => tf!("{name} — 새 버전 {} 있음(⋯ → 정보)", "{name} — version {} available (⋯ → About)", r.version),
            None => name,
        }
    });
    ui::set_text(h, &s);
}

fn language_file() -> PathBuf {
    watch::data_dir().join("언어.txt")
}

/// 고른 언어 `ko`·`en`. 고른 적이 없으면 비어 있고 윈도 언어를 따른다.
pub fn load_language() -> String {
    std::fs::read_to_string(language_file()).unwrap_or_default().trim().to_string()
}

/// 한국어와 영어를 바꾸고 적어 둔다. 오른쪽 클릭 메뉴를 등록해 두었으면 그 글도 새 언어로 고친다.
fn switch_language(h: HWND) {
    let to = lang::other().1;
    lang::set(to);
    let _ = std::fs::create_dir_all(watch::data_dir());
    let _ = std::fs::write(language_file(), to);
    for (ko, en, id, _) in BUTTONS {
        ui::set_text(item(h, id), t(ko, en));
    }
    ui::set_text(item(h, UP), t(UP_TEXT.0, UP_TEXT.1));
    fonts(h, ui::dpi(h));
    reload(h);
    if menu::registered() {
        if let Err(e) = menu::register() {
            ui::tell(h, t("오른쪽 클릭 메뉴", "Right-click menu"), &e);
        }
    }
}

fn fonts(h: HWND, dpi: u32) {
    for id in BUTTONS.iter().map(|b| b.2).chain([UP, PATH, LIST, STATUS]) {
        let size = if id == STATUS || id == UP { 9 } else { 10 };
        unsafe { SendMessageW(item(h, id), WM_SETFONT, ui::font(dpi, size, false) as usize, 1) };
    }
}

fn update_file() -> PathBuf {
    watch::data_dir().join("업데이트.txt")
}

fn load_update() -> update::Saved {
    let s = std::fs::read_to_string(update_file()).unwrap_or_default();
    let get = |k: &str| s.lines().find_map(|l| l.strip_prefix(k)).unwrap_or("").trim().to_string();
    update::Saved { daily: get("새 버전 확인=") != "끔", checked: get("확인한 날="), noticed: get("새 버전=") }
}

fn save_update(u: &update::Saved) {
    let _ = std::fs::create_dir_all(watch::data_dir());
    let on = if u.daily { "켬" } else { "끔" };
    let _ = std::fs::write(update_file(), format!("새 버전 확인={on}\r\n확인한 날={}\r\n새 버전={}\r\n", u.checked, u.noticed));
}

fn about_box(h: HWND) {
    let r = about::show(h, about::About {
        app: KIT,
        what: t("압축 파일을 만들고 풀고, 그 안의 파일을 바로 고칩니다.", "Creates and extracts archives, and edits the files inside them."),
        license: include_str!("../../LICENSE"),
        parts: t("함께 든 부품\n\n7-Zip 26.06 — Igor Pavlov\nhttps://www.7-zip.org\nLGPL 2.1 이상, unRAR 제한 포함. zip이 아닌 형식을 풉니다. 따로 된 파일(engine\\7zz.exe)로 함께 넣었고, 라이선스 전문과 소스 주소는 engine\\7-Zip-License.txt에 있습니다.\n\nRust 부품 — aes, core_detect, crc32fast, ctr, encoding_rs, flate2, getrandom, hmac, pbkdf2, sha1, simdutf8, unicode-normalization, windows-sys, zlib-rs 등\nMIT, Apache 2.0, BSD 3-Clause, Zlib, Unicode 3.0 가운데 하나", "Included components\n\n7-Zip 26.06 — Igor Pavlov\nhttps://www.7-zip.org\nLGPL 2.1 or later, with the unRAR restriction. It extracts formats other than zip. It is included as a separate file (engine\\7zz.exe); the license texts and source address are in engine\\7-Zip-License.txt.\n\nRust components — aes, core_detect, crc32fast, ctr, encoding_rs, flate2, getrandom, hmac, pbkdf2, sha1, simdutf8, unicode-normalization, windows-sys, zlib-rs and others\nEach under MIT, Apache 2.0, BSD 3-Clause, Zlib or Unicode 3.0"),
        saved: load_update(),
        found: with(|s| s.news.clone()),
    });
    save_update(&r.saved);
    with(|s| s.news = r.found);
    title(h);
    if r.replaced {
        // 보던 압축은 새 프로그램이 다시 연다.
        let path = with(|s| s.archive.is_some().then(|| s.path.to_string_lossy().into_owned()));
        match update::restart(&path.iter().map(|s| s.as_str()).collect::<Vec<_>>()) {
            Ok(()) => unsafe { PostMessageW(h, WM_CLOSE, 0, 0); },
            Err(_) => ui::tell(h, t("다품집", "DapumZip"), t("새 버전으로 바꿨습니다. 프로그램을 닫았다가 다시 열어 주세요.", "Updated to the new version. Please close the program and open it again.")),
        }
    }
}

unsafe fn fill(d: &mut NMLVDISPINFOW) {
    let it = &mut d.item;
    let Ok(text) = STATE.with(|s| {
        let mut s = s.try_borrow_mut().map_err(|_| ())?;
        let row = s.rows.get(it.iItem as usize).cloned().ok_or(())?;
        let (key, name) = match &row {
            Row::Folder { name, .. } => ("/".to_string(), name.clone()),
            Row::File(i) => {
                let n = s.items[*i].name.rsplit('/').next().unwrap_or("").to_string();
                (n.rsplit_once('.').map_or(String::new(), |e| e.1.to_lowercase()), n)
            }
            Row::Recent(p) => (p.extension().unwrap_or_default().to_string_lossy().to_lowercase(), file_name(p)),
        };
        if it.mask & LVIF_IMAGE != 0 {
            it.iImage = *s.icons.entry(key.clone()).or_insert_with(|| {
                let mut info: SHFILEINFOW = std::mem::zeroed();
                let (n, a) = if key == "/" { ("d".to_string(), FILE_ATTRIBUTE_DIRECTORY) } else { (format!("a.{key}"), FILE_ATTRIBUTE_NORMAL) };
                let flags = SHGFI_USEFILEATTRIBUTES | SHGFI_SYSICONINDEX | SHGFI_SMALLICON;
                SHGetFileInfoW(wide(n).as_ptr(), a, &mut info, size_of::<SHFILEINFOW>() as u32, flags);
                info.iIcon
            });
        }
        Ok::<_, ()>(match (it.iSubItem, &row) {
            (0, _) => name,
            (1, Row::Folder { size, .. }) => size_text(*size),
            (3, Row::Folder { count, .. }) => if english() { many(*count, "file") } else { format!("파일 {count}개") },
            (1, Row::File(i)) => size_text(s.items[*i].size),
            (2, Row::File(i)) => size_text(s.items[*i].packed),
            (3, Row::File(i)) => s.items[*i].modified.map(time_text).unwrap_or_default(),
            (1, Row::Recent(p)) => p.parent().map(|p| p.display().to_string()).unwrap_or_default(),
            _ => String::new(),
        })
    }) else {
        return;
    };
    if it.mask & LVIF_TEXT != 0 && it.cchTextMax > 0 {
        let w: Vec<u16> = text.encode_utf16().take(it.cchTextMax as usize - 1).chain([0]).collect();
        std::ptr::copy_nonoverlapping(w.as_ptr(), it.pszText, w.len());
    }
}

unsafe fn notify(h: HWND, n: &NMHDR, lp: LPARAM) -> LRESULT {
    match n.code {
        LVN_GETDISPINFOW => fill(&mut *(lp as *mut NMLVDISPINFOW)),
        LVN_ITEMCHANGED | LVN_ODSTATECHANGED if !BUSY.get() => {
            if STATE.with(|s| s.try_borrow().is_ok()) {
                selection_changed(h);
            }
        }
        LVN_ITEMACTIVATE => {
            let i = (*(lp as *const NMITEMACTIVATE)).iItem;
            if i >= 0 {
                run_once(h, || activate(h, i as usize));
            }
        }
        LVN_COLUMNCLICK => {
            let c = (*(lp as *const NMLISTVIEW)).iSubItem as usize;
            with(|s| s.sort = (c, s.sort.0 == c && !s.sort.1));
            refresh(h);
        }
        LVN_KEYDOWN => {
            let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
            match (*(lp as *const NMLVKEYDOWN)).wVKey {
                VK_BACK => go_up(h),
                VK_DELETE => run_once(h, || remove(h)),
                VK_A if ctrl => {
                    let all = LVITEMW { state: LVIS_SELECTED, stateMask: LVIS_SELECTED, ..std::mem::zeroed() };
                    SendMessageW(item(h, LIST), LVM_SETITEMSTATE, usize::MAX, &all as *const _ as isize);
                }
                VK_O if ctrl => run_once(h, || command(h, OPEN)),
                _ => {}
            }
        }
        NM_RCLICK => {
            let (open, writable) = with(|s| (s.archive.is_some(), s.read_only.is_none()));
            if open && !selected(h).is_empty() {
                let mut m = vec![(t("열기", "Open"), VIEW), (t("선택한 것 풀기", "Extract selected"), SOME)];
                if writable {
                    m.extend([("", 0), (t("지우기", "Delete"), REMOVE)]);
                }
                let id = popup(h, None, &m);
                if id != 0 {
                    run_once(h, || command(h, id));
                }
            }
        }
        _ => {}
    }
    0
}

/// 한 가지 일을 하는 동안에는 다른 일과 저장 살피기를 시작하지 않는다.
fn run_once(_: HWND, f: impl FnOnce()) {
    if !BUSY.replace(true) {
        f();
        BUSY.set(false);
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = ui::color(msg, wp as HDC, lp as HWND) {
        return r;
    }
    match msg {
        WM_SIZE => {
            layout(h);
            0
        }
        WM_GETMINMAXINFO => {
            let d = ui::dpi(h) as i32;
            (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 740 * d / 96, y: 360 * d / 96 };
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            fonts(h, (wp & 0xFFFF) as u32);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            0
        }
        WM_START => {
            run_once(h, || {
                let saved = watch::recover();
                if !saved.is_empty() {
                    let names: Vec<String> = saved.iter().map(|p| file_name(p)).collect();
                    ui::tell_list(h, t("지난번에 고친 파일", "Files edited last time"), &tf!("압축에 들어가지 못한 내용이 있어 「{}」 폴더에 옮겨 두었습니다.", "Some edits had not been put into the archive. They were moved to the “{}” folder.", watch::copies_name()), &names);
                }
                let files = with(|s| std::mem::take(&mut s.start));
                match &files[..] {
                    [] => {}
                    [one] if !one.is_dir() => open_archive(h, one),
                    _ => new_archive(h, &files),
                }
            });
            0
        }
        WM_NEWS => {
            if let Some(r) = about::daily_found() {
                let mut u = load_update();
                u.learn(&r);
                save_update(&u);
                with(|s| s.news = r);
                title(h);
            }
            0
        }
        WM_NOTIFY => {
            let n = &*(lp as *const NMHDR);
            if n.idFrom == LIST as usize { notify(h, n, lp) } else { DefWindowProcW(h, msg, wp, lp) }
        }
        WM_COMMAND => {
            if (wp >> 16) as u32 == BN_CLICKED {
                let id = (wp & 0xFFFF) as i32;
                run_once(h, || command(h, id));
                if IsWindowEnabled(h) != 0 {
                    SetFocus(item(h, LIST));
                }
            }
            0
        }
        WM_TIMER => {
            run_once(h, || {
                SAVING.set((true, false));
                watch_files(h, false);
                if SAVING.replace((false, false)).1 {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            });
            0
        }
        WM_DROPFILES => {
            let d = wp as HDROP;
            let n = DragQueryFileW(d, u32::MAX, null_mut(), 0);
            let mut files = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(d, i, null_mut(), 0);
                let mut b = vec![0u16; len as usize + 1];
                DragQueryFileW(d, i, b.as_mut_ptr(), len + 1);
                files.push(ui::from_wide(b.as_ptr()));
            }
            DragFinish(d);
            SetForegroundWindow(h);
            run_once(h, || dropped(h, files));
            0
        }
        WM_CLOSE => {
            if SAVING.get().0 {
                SAVING.set((true, true));
                return 0;
            }
            run_once(h, || {
                if may_close(h) {
                    let s = with(|s| {
                        s.archive = None;
                        s.opened.clear();
                        s.session.take()
                    });
                    if let Some(s) = s {
                        s.close();
                    }
                    DestroyWindow(h);
                }
            });
            0
        }
        // 윈도를 끌 때 — 저장된 것은 사본까지 남긴다. 나머지는 다음에 켤 때 살린다.
        WM_ENDSESSION if wp != 0 => {
            with(|s| {
                for o in &mut s.opened {
                    let _ = o.check(true);
                }
            });
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(name: &str, dir: bool, size: u64) -> Item {
        Item { name: name.into(), dir, size, packed: size / 2, encrypted: false, modified: None }
    }

    #[test]
    fn rows_show_one_folder() {
        let items = [it("원고/10화.hwp", false, 5), it("원고/2화.hwp", false, 7), it("원고/그림/a.png", false, 3), it("빈 폴더", true, 0), it("읽기.txt", false, 1)];
        let f = |n: &str, size, count| Row::Folder { name: n.into(), size, count };
        assert_eq!(build_rows(&items, "", (0, false)), [f("빈 폴더", 0, 0), f("원고", 15, 3), Row::File(4)]);
        assert_eq!(build_rows(&items, "원고", (0, false)), [f("그림", 3, 1), Row::File(1), Row::File(0)]);
        assert_eq!(build_rows(&items, "원고", (1, false)), [f("그림", 3, 1), Row::File(0), Row::File(1)]);
        assert_eq!(parent("a/b"), "a");
        assert_eq!(parent("a"), "");
    }
}
