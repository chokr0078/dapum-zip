//! 오른쪽 클릭 메뉴 — 레지스트리에 적기·지우기, 여러 파일을 한 번에 받기.
//!
//! 모두 지금 사용자의 것(HKCU)에만 적으므로 관리자 권한이 필요 없고, 해제하면 적은 것만 지운다.

use crate::lang::t;
use crate::{tf, ui};
use dapumzip_core::util::wide;
use std::cell::RefCell;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 시험할 때는 `DAPUMZIP_REG` 로 준 키 아래에만 적는다.
fn root() -> String {
    std::env::var("DAPUMZIP_REG").unwrap_or_else(|_| "Software".into())
}
const PROG: &str = "DapumZip.Archive";
const EXTS: [&str; 17] = [
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "tzst", "lzh", "iso", "cab", "arj", "z01",
];

struct Value {
    key: String,
    name: &'static str,
    data: String,
}

struct Plan {
    values: Vec<Value>,
    /// 해제할 때 통째로 지울 키. 모두 우리 이름이 들어 있다.
    trees: Vec<String>,
    /// 남의 키 안에 적은 우리 값.
    singles: Vec<(String, &'static str)>,
}

fn plan(exe: &str) -> Plan {
    let root = root();
    let classes = format!(r"{root}\Classes");
    let mut p = Plan { values: Vec::new(), trees: Vec::new(), singles: Vec::new() };
    let mut verb = |place: String, n: u32, label: &str, arg: &str| {
        let key = format!(r"{classes}\{place}\shell\DapumZip.{n}");
        for (name, data) in [("", label.to_string()), ("Icon", format!("\"{exe}\",0")), ("MultiSelectModel", "Player".into())] {
            p.values.push(Value { key: key.clone(), name, data });
        }
        p.values.push(Value { key: format!(r"{key}\command"), name: "", data: format!("\"{exe}\" {arg} \"%1\"") });
        p.trees.push(key);
    };
    for e in EXTS {
        verb(format!(r"SystemFileAssociations\.{e}"), 1, t("여기에 풀기", "Extract here"), "/here");
        verb(format!(r"SystemFileAssociations\.{e}"), 2, t("폴더로 풀기", "Extract to folder"), "/folder");
    }
    for place in ["*", "Directory"] {
        verb(place.into(), 3, t("zip으로 압축", "Compress to zip"), "/zip");
        verb(place.into(), 4, t("나눠서·암호로 압축…", "Compress with split or password…"), "/options");
    }
    let prog = format!(r"{classes}\{PROG}");
    let cap = format!(r"{root}\DapumZip\Capabilities");
    let apps = format!(r"{root}\RegisteredApplications");
    let mut add = |key: String, name: &'static str, data: String| p.values.push(Value { key, name, data });
    add(prog.clone(), "", t("압축 파일", "Archive").into());
    add(format!(r"{prog}\DefaultIcon"), "", format!("\"{exe}\",1"));
    add(format!(r"{prog}\shell\open\command"), "", format!("\"{exe}\" \"%1\""));
    add(cap.clone(), "ApplicationName", t("다품집", "DapumZip").into());
    add(cap.clone(), "ApplicationDescription", t("광고 없는 압축 프로그램", "Archive tool with no ads").into());
    add(apps.clone(), "DapumZip", cap.clone());
    p.singles.push((apps, "DapumZip"));
    for e in EXTS {
        let open = format!(r"{classes}\.{e}\OpenWithProgids");
        add(open.clone(), PROG, String::new());
        p.singles.push((open, PROG));
    }
    p.trees.push(prog);
    p.trees.push(format!(r"{root}\DapumZip"));
    // 확장자마다의 이름은 값 이름이 되므로 따로 만든다.
    for (e, dot) in EXTS.iter().zip(DOTTED) {
        debug_assert_eq!(&dot[1..], *e);
        p.values.push(Value { key: format!(r"{cap}\FileAssociations"), name: dot, data: PROG.into() });
    }
    p
}

const DOTTED: [&str; 17] = [
    ".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".bz2", ".tbz2", ".xz", ".txz", ".zst", ".tzst", ".lzh", ".iso", ".cab", ".arj", ".z01",
];

fn exe() -> String {
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default()
}

pub fn registered() -> bool {
    let key = wide(format!(r"{}\Classes\*\shell\DapumZip.3\command", root()));
    let mut b = [0u16; 1024];
    let mut n = 2048u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), null(), RRF_RT_REG_SZ, null_mut(), b.as_mut_ptr() as _, &mut n) };
    r == 0 && String::from_utf16_lossy(&b[..n as usize / 2]).contains(&exe())
}

pub fn register() -> Result<(), String> {
    for v in plan(&exe()).values {
        let data = wide(&v.data);
        let name = wide(v.name);
        let r = unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, wide(&v.key).as_ptr(), name.as_ptr(), REG_SZ, data.as_ptr() as _, data.len() as u32 * 2)
        };
        if r != 0 {
            unregister();
            return Err(tf!("메뉴를 적지 못했습니다: {}", "Could not register the menu: {}", std::io::Error::from_raw_os_error(r as i32)));
        }
    }
    refresh();
    Ok(())
}

pub fn unregister() {
    let p = plan(&exe());
    unsafe {
        for t in &p.trees {
            RegDeleteTreeW(HKEY_CURRENT_USER, wide(t).as_ptr());
        }
        for (k, v) in &p.singles {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(k).as_ptr(), wide(v).as_ptr());
        }
    }
    refresh();
}

fn refresh() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, null(), null()) };
}

thread_local! {
    static GOT: RefCell<(Vec<PathBuf>, Option<Instant>)> = const { RefCell::new((Vec::new(), None)) };
}

unsafe extern "system" fn collect_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        let c = &*(lp as *const COPYDATASTRUCT);
        if c.lpData.is_null() || c.cbData > 1 << 17 {
            return 0;
        }
        let s = std::slice::from_raw_parts(c.lpData as *const u16, c.cbData as usize / 2);
        use std::os::windows::ffi::OsStringExt;
        GOT.with_borrow_mut(|g| {
            g.0.push(OsString::from_wide(s).into());
            g.1 = Some(Instant::now());
        });
        return 1;
    }
    DefWindowProcW(h, msg, wp, lp)
}

/// 탐색기는 고른 파일마다 프로그램을 하나씩 띄운다. 먼저 뜬 것이 나머지의 파일을 넘겨받는다.
/// 넘겨주기만 한 프로그램은 `None` 을 받고 조용히 끝난다.
pub fn gather(verb: &str, files: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
    let name = format!("DapumZipCollect{}", verb.replace('/', "-"));
    let class = wide(&name);
    unsafe {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mutex = loop {
            let m = CreateMutexW(null(), 0, wide(format!(r"Local\{name}")).as_ptr());
            if m.is_null() || GetLastError() != ERROR_ALREADY_EXISTS {
                break m;
            }
            CloseHandle(m);
            let h = FindWindowExW(HWND_MESSAGE, null_mut(), class.as_ptr(), null());
            if !h.is_null() {
                let sent = files.iter().all(|f| {
                    use std::os::windows::ffi::OsStrExt;
                    let w: Vec<u16> = f.as_os_str().encode_wide().collect();
                    let c = COPYDATASTRUCT { dwData: 0, cbData: w.len() as u32 * 2, lpData: w.as_ptr() as _ };
                    SendMessageW(h, WM_COPYDATA, 0, &c as *const _ as isize) == 1
                });
                if sent {
                    return None;
                }
            }
            if Instant::now() > deadline {
                return Some(files);
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let c = WNDCLASSW {
            lpfnWndProc: Some(collect_proc),
            hInstance: ui::instance(),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&c);
        let h = CreateWindowExW(0, class.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), ui::instance(), null());
        let start = Instant::now();
        // 마지막 파일이 온 뒤 0.3초 동안 더 오지 않으면 시작한다.
        loop {
            let last = GOT.with_borrow(|g| g.1).unwrap_or(start);
            if last.elapsed() > Duration::from_millis(300) {
                break;
            }
            MsgWaitForMultipleObjects(0, null(), 0, 30, QS_ALLINPUT);
            let mut m: MSG = std::mem::zeroed();
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
        }
        DestroyWindow(h);
        if !mutex.is_null() {
            CloseHandle(mutex);
        }
    }
    let mut all = files;
    all.extend(GOT.with_borrow_mut(|g| std::mem::take(&mut g.0)));
    all.sort();
    all.dedup();
    Some(all)
}


pub fn absolute(p: &str) -> PathBuf {
    std::path::absolute(Path::new(p)).unwrap_or_else(|_| p.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unregister_covers_everything_registered() {
        let p = plan(r"C:\앱\DapumZip.exe");
        for v in &p.values {
            let covered = p.trees.iter().any(|t| v.key == *t || v.key.starts_with(&format!(r"{t}\")))
                || p.singles.iter().any(|(k, n)| *k == v.key && *n == v.name);
            assert!(covered, "{} {}", v.key, v.name);
        }
        // 남의 키를 통째로 지우는 일이 없어야 한다.
        assert!(p.trees.iter().all(|t| t.rsplit('\\').next().unwrap().starts_with("DapumZip")));
    }

    /// `APPKIT_LANG=en cargo test` 로도 돌린다.
    #[test]
    fn menu_follows_language() {
        let hangul = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        let p = plan(r"C:\app\DapumZip.exe");
        let labels: Vec<&str> = p.values.iter().filter(|v| (v.key.contains(r"\shell\DapumZip.") && !v.key.ends_with("command") || v.key.contains("Capabilities")) && (v.name.is_empty() || v.name.starts_with("Application"))).map(|v| &v.data[..]).collect();
        assert_eq!(labels.len(), EXTS.len() * 2 + 4 + 2);
        assert!(labels.iter().all(|s| hangul(s) != crate::lang::english()), "{labels:?}");
    }
}
