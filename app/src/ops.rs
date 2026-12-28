//! 창과 오른쪽 클릭 메뉴가 함께 쓰는 일 — 새로 압축하기와 풀기.

use crate::lang::{many, t};
use crate::tf;
use crate::ui::{self, Dialog, CANCEL, OK};
use dapumzip_core::archive::{folder_name, Archive};
use dapumzip_core::extract::{self, Conflict};
use dapumzip_core::util::free_name;
use dapumzip_core::write::{self, MIN_SPLIT};
use dapumzip_core::{Error, Item, Res};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

pub type Shared = Arc<Mutex<Archive>>;

/// `\\?\` 를 뗀, 사람과 탐색기가 읽는 경로.
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{r}"));
    }
    s.strip_prefix(r"\\?\").map_or_else(|| p.to_path_buf(), PathBuf::from)
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// 암호가 필요하다고 하면 묻고 다시 한다.
pub fn with_password<T>(
    owner: HWND,
    name: &str,
    password: &mut Option<String>,
    mut f: impl FnMut(Option<&str>) -> Res<T>,
) -> Res<T> {
    loop {
        let wrong = match f(password.as_deref()) {
            Err(Error::NeedPassword) => false,
            Err(Error::WrongPassword) => true,
            r => return r,
        };
        *password = Some(ui::ask_password(owner, name, wrong).ok_or(Error::Cancelled)?);
    }
}

pub fn failed(owner: HWND, title: &str, e: &Error) {
    if !matches!(e, Error::Cancelled) {
        ui::tell(owner, title, &e.to_string());
    }
}

pub fn open(owner: HWND, path: &Path, password: &mut Option<String>) -> Res<Archive> {
    with_password(owner, &file_name(path), password, |pw| {
        ui::job(owner, t("여는 중", "Opening"), |prog| Archive::open(path, pw, prog))
    })
}

fn default_target(files: &[PathBuf]) -> PathBuf {
    let dir = files[0].parent().unwrap_or(Path::new("."));
    let name = match files {
        [one] if one.is_dir() => file_name(one),
        [one] => one.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        _ => dir.file_name().map_or_else(|| t("압축", "Archive").into(), |n| n.to_string_lossy().into_owned()),
    };
    dir.join(format!("{}.zip", name.trim_matches(['\\', '/', ':'])))
}

struct Plan {
    target: PathBuf,
    opt: write::Options,
}

/// 새로 압축한다. `quick` 이면 묻지 않고 바로. 만든 파일(분할이면 마지막 zip)을 돌려준다.
pub fn create(owner: HWND, files: &[PathBuf], quick: bool) -> Option<PathBuf> {
    if files.is_empty() {
        return None;
    }
    let plan = if quick {
        Plan { target: free_name(&default_target(files)), opt: write::Options::default() }
    } else {
        options(owner, files)?
    };
    let run = ui::job(owner, t("압축하는 중", "Compressing"), |prog| {
        let mut skipped = Vec::new();
        let inputs = write::collect(files, &mut skipped);
        if inputs.is_empty() {
            return Err(Error::Bad(skipped.pop().unwrap_or_else(|| t("압축할 것이 없습니다", "There is nothing to compress").into())));
        }
        let mut s = write::create(&plan.target, &inputs, &plan.opt, prog)?;
        s.skipped.extend(skipped);
        Ok(s)
    });
    match run {
        Ok(s) => {
            if !s.skipped.is_empty() {
                let head = tf!("압축은 만들었지만 {}개를 넣지 못했습니다.", "The archive was created, but some files could not be added ({}).", s.skipped.len());
                ui::tell_list(owner, t("빠진 파일", "Skipped files"), &head, &s.skipped);
            }
            s.files.last().map(|p| plain(p))
        }
        Err(e) => {
            failed(owner, t("압축하지 못했습니다", "Could not compress"), &e);
            None
        }
    }
}

/// 나눌 크기(MB). 0 은 나누지 않음과 직접 입력.
const SPLITS: [u64; 5] = [0, 10, 25, 100, 0];

fn options(owner: HWND, files: &[PathBuf]) -> Option<Plan> {
    const FIND: i32 = 201;
    const SPLIT: i32 = 202;
    const SHOW: i32 = 203;
    const LEVEL: i32 = 204;
    let first = free_name(&default_target(files));
    let mut dir = first.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut d = Dialog::new(owner, t("새로 압축", "New archive"), 520);
    let what = match files {
        [one] => file_name(one),
        _ => tf!("{} 외 {}개", "{} and {} more", file_name(&files[0]), files.len() - 1),
    };
    d.text(&what, true);
    let name = d.edit(t("파일 이름", "File name"), &file_name(&first), false, None);
    let place = d.edit(t("놓을 곳", "Save in"), &dir.display().to_string(), false, Some((t("찾기", "Browse"), FIND)));
    let split = d.combo(t("나누기", "Split"), &[t("나누지 않음", "Do not split"), "10MB", t("25MB (메일)", "25MB (email)"), "100MB", t("직접 입력", "Custom size")], 0, SPLIT);
    let mb = d.edit(t("조각 크기(MB)", "Part size (MB)"), "", false, None);
    let pw = d.edit(t("암호", "Password"), "", true, None);
    let pw2 = d.edit(t("암호 확인", "Confirm"), "", true, None);
    let show = d.check(t("암호 보이기", "Show password"), false, SHOW);
    d.hint(t("암호를 걸어도 파일 이름은 그대로 보입니다.\r\n암호를 잊으면 풀 수 없습니다.", "File names stay visible even with a password.\r\nA forgotten password cannot be recovered."));
    let level = d.combo(t("압축 정도", "Level"), &[t("보통", "Normal"), t("빠르게", "Fast"), t("작게", "Smallest")], 0, LEVEL);
    unsafe { EnableWindow(mb, 0) };
    d.show(&[(t("압축", "Compress"), OK), (t("취소", "Cancel"), CANCEL)]);
    loop {
        match d.wait() {
            CANCEL => return None,
            FIND => {
                if let Some(p) = ui::pick(d.hwnd, ui::Pick::Folder, t("놓을 곳", "Save in"), Some(&dir)).pop() {
                    ui::set_text(place, &p.display().to_string());
                    dir = p;
                }
            }
            SPLIT => {
                let i = ui::chosen(split);
                unsafe { EnableWindow(mb, (i == 4) as i32) };
                ui::set_text(mb, &if SPLITS[i] > 0 { SPLITS[i].to_string() } else { String::new() });
            }
            SHOW => ui::show_password(&[pw, pw2], ui::checked(show)),
            OK => {
                let say = |s: &str| ui::tell(d.hwnd, t("새로 압축", "New archive"), s);
                let mut n = ui::text_of(name).trim().to_string();
                if n.is_empty() || n.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
                    say(t("파일 이름을 다시 적어 주세요. \\ / : * ? \" < > | 는 쓸 수 없습니다.", "Please enter another file name. It cannot contain \\ / : * ? \" < > |"));
                    continue;
                }
                if !n.to_lowercase().ends_with(".zip") {
                    n += ".zip";
                }
                let dir = PathBuf::from(ui::text_of(place).trim());
                if !dir.is_dir() {
                    say(t("놓을 폴더가 없습니다.", "That folder does not exist."));
                    continue;
                }
                let size = match ui::chosen(split) {
                    0 => None,
                    4 => match ui::text_of(mb).trim().parse::<f64>() {
                        Ok(v) if v * 1048576.0 >= MIN_SPLIT as f64 && v < 1e7 => Some((v * 1048576.0) as u64),
                        _ => {
                            say(t("조각 크기를 1MB 이상의 숫자로 적어 주세요.", "Enter the part size as a number, 1 MB or more."));
                            continue;
                        }
                    },
                    // 「10MB 까지」를 십진수로 재는 곳에서도 걸리지 않게 한다.
                    i => Some(SPLITS[i] * 1_000_000),
                };
                let (a, b) = (ui::text_of(pw), ui::text_of(pw2));
                if a != b {
                    say(t("두 암호가 다릅니다.", "The passwords do not match."));
                    continue;
                }
                let mut target = dir.join(&n);
                let mut overwrite = false;
                if ui::exists(&target) {
                    match ui::ask(d.hwnd, t("이미 있습니다", "Already exists"), &tf!("「{n}」이 이미 있습니다.", "“{n}” already exists."), &[t("다른 이름으로", "Keep both"), t("바꾸기", "Replace"), t("취소", "Cancel")]) {
                        Some(0) => target = free_name(&target),
                        Some(1) => overwrite = true,
                        _ => continue,
                    }
                }
                return Some(Plan {
                    target,
                    opt: write::Options {
                        level: [6, 1, 9][ui::chosen(level)],
                        split: size,
                        password: (!a.is_empty()).then_some(a),
                        threads: 0,
                        overwrite,
                    },
                });
            }
            _ => {}
        }
    }
}

/// 겹치는 파일이 있으면 어떻게 할지 묻는다. 그만두면 `false`.
fn settle(owner: HWND, items: &[Item], opt: &mut extract::Options) -> bool {
    let n = extract::conflicts(items, opt);
    if n == 0 {
        return true;
    }
    let text = tf!("같은 이름의 파일이 이미 {n}개 있습니다.\r\n「둘 다 남기기」를 고르면 새 파일 이름에 (2)가 붙습니다.", "Files with the same name already exist: {n}\r\n“Keep both” adds (2) to the new file names.");
    opt.conflict = match ui::ask(owner, t("이미 있습니다", "Already exists"), &text, &[t("둘 다 남기기", "Keep both"), t("덮어쓰기", "Overwrite"), t("건너뛰기", "Skip"), t("취소", "Cancel")]) {
        Some(0) => Conflict::KeepBoth,
        Some(1) => Conflict::Overwrite,
        Some(2) => Conflict::Skip,
        _ => return false,
    };
    true
}

/// 실제로 푼다. 다 풀었으면 `true`.
pub fn extract(owner: HWND, a: &Shared, items: &[Item], mut opt: extract::Options, password: &mut Option<String>) -> bool {
    if !settle(owner, items, &mut opt) {
        return false;
    }
    let name = a.lock().map_or_else(|_| String::new(), |a| file_name(&a.path));
    let r = with_password(owner, &name, password, |pw| {
        opt.password = pw.map(str::to_owned);
        ui::job(owner, t("푸는 중", "Extracting"), |prog| a.lock().map_err(|_| Error::Bad(t("압축을 쓸 수 없습니다", "The archive cannot be used").into()))?.extract(&opt, prog))
    });
    match r {
        Ok(r) if r.problems.is_empty() => true,
        Ok(r) => {
            let head = tf!("{}개를 풀었습니다. 아래는 확인해 주세요.", "Extracted {}. Please check the following.", if crate::lang::english() { many(r.files, "file") } else { r.files.to_string() });
            ui::tell_list(owner, t("풀기", "Extract"), &head, &r.problems);
            r.files > 0
        }
        Err(e) => {
            failed(owner, t("풀지 못했습니다", "Could not extract"), &e);
            false
        }
    }
}

/// 풀 곳을 묻는다. (폴더, 끝나면 열지)
pub fn ask_dest(owner: HWND, archive: &Path, what: &str) -> Option<(PathBuf, bool)> {
    const FIND: i32 = 201;
    let parent = archive.parent().unwrap_or(Path::new("."));
    let mut d = Dialog::new(owner, t("풀기", "Extract"), 540);
    d.text(what, true);
    let place = d.edit(t("풀 곳", "Extract to"), &parent.join(folder_name(archive)).display().to_string(), false, Some((t("찾기", "Browse"), FIND)));
    let open = d.check(t("끝나면 폴더 열기", "Open the folder when done"), true, 202);
    d.show(&[(t("풀기", "Extract"), OK), (t("취소", "Cancel"), CANCEL)]);
    loop {
        match d.wait() {
            CANCEL => return None,
            FIND => {
                if let Some(p) = ui::pick(d.hwnd, ui::Pick::Folder, t("풀 곳", "Extract to"), Some(parent)).pop() {
                    ui::set_text(place, &p.display().to_string());
                }
            }
            OK => {
                let p = PathBuf::from(ui::text_of(place).trim());
                if p.is_absolute() {
                    return Some((p, ui::checked(open)));
                }
                ui::tell(d.hwnd, t("풀기", "Extract"), t("풀 폴더를 C:\\ 처럼 드라이브부터 적어 주세요.", "Enter the full path of the folder, starting with a drive such as C:\\"));
            }
            _ => {}
        }
    }
}

/// 오른쪽 클릭 「여기에 풀기」·「폴더로 풀기」.
pub fn extract_here(path: &Path, folder: bool) -> bool {
    let owner = std::ptr::null_mut();
    let mut password = None;
    let a = match open(owner, path, &mut password) {
        Ok(a) => a,
        Err(e) => {
            failed(owner, t("열지 못했습니다", "Could not open"), &e);
            return false;
        }
    };
    let parent = path.parent().unwrap_or(Path::new("."));
    let name = folder_name(path);
    // 압축 안이 이미 같은 이름의 폴더 하나면 폴더를 겹쳐 만들지 않는다.
    let dest = if folder && a.single_root() != Some(&name) { parent.join(name) } else { parent.to_path_buf() };
    let items = a.items.clone();
    extract(owner, &Arc::new(Mutex::new(a)), &items, extract::Options::to(dest), &mut password)
}
