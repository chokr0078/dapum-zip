//! 7z·rar·tar 같은 다른 형식 — 함께 두는 7-Zip 실행 파일에 맡긴다. 풀기만 한다.
//!
//! 암호는 명령줄에 적으면 다른 프로그램이 볼 수 있으므로 표준 입력으로 넘긴다.

use crate::lang::t;
use crate::extract::{self, Placer, Report};
use crate::names::{nfc, safe_path};
use crate::util::{self, long};
use crate::{At, Error, Item, Progress, Res};
use std::fs;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// 이 프로그램이 만든 임시 폴더. 사라질 때 스스로 치운다.
pub struct TempDir(PathBuf);

impl TempDir {
    /// 새로 만든 폴더만 맡는다. 이미 있는 폴더는 절대 쓰지 않는다.
    pub fn new(parent: &Path) -> Res<TempDir> {
        static N: AtomicU32 = AtomicU32::new(0);
        fs::create_dir_all(long(parent)).at(parent)?;
        loop {
            let n = N.fetch_add(1, Ordering::Relaxed);
            let p = long(parent).join(format!("~{}-{n}.dapumzip-tmp", std::process::id()));
            match fs::create_dir(&p) {
                Ok(()) => return Ok(TempDir(p)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(Error::Io(p, e)),
            }
        }
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Other {
    /// 7-Zip 에 넘기는 파일. `.tar.gz` 처럼 두 겹이면 한 겹 벗긴 tar.
    file: PathBuf,
    names: Vec<String>,
    _inner: Option<TempDir>,
}

fn program() -> Res<PathBuf> {
    let exe = std::env::current_exe().at(Path::new("."))?;
    let near = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut tries = vec![near.join("engine").join("7zz.exe")];
    if let Some(p) = std::env::var_os("DAPUMZIP_ENGINE") {
        tries.insert(0, p.into());
    }
    tries
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| Error::Unsupported(t("7-Zip 엔진(engine\\7zz.exe)이 없어 이 형식을 열 수 없습니다", "This format needs the 7-Zip engine (engine\\7zz.exe), which is missing").into()))
}

fn start(args: &[&std::ffi::OsStr], password: Option<&str>) -> Res<Child> {
    let exe = program()?;
    let mut child = Command::new(&exe)
        // 「--」 뒤에 오는 것은 모두 파일 이름으로 읽히므로 명령 바로 다음에 둔다.
        .args(&args[..1])
        .args(["-sccUTF-8", "-scsUTF-8", "-bb0"])
        .args(&args[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // 검은 창을 띄우지 않는다.
        .creation_flags(0x0800_0000)
        .spawn()
        .at(&exe)?;
    if let Some(mut i) = child.stdin.take() {
        if let Some(p) = password {
            let _ = i.write_all(p.as_bytes());
            let _ = i.write_all(b"\n");
        }
    }
    Ok(child)
}

fn explain(err: &str, asked: bool, had: bool) -> Error {
    if err.contains("Wrong password") || err.contains("Break signaled") || asked {
        return if had { Error::WrongPassword } else { Error::NeedPassword };
    }
    if err.contains("Cannot open the file as") || err.contains("Can not open the file as") || err.contains("Cannot open file as") {
        return Error::Bad(t("열 수 없는 형식이거나 망가진 파일입니다", "The format is not supported or the file is damaged").into());
    }
    if err.contains("Missing volume") || err.contains("Unexpected end of archive") {
        return Error::Bad(t("끝까지 들어 있지 않습니다. 덜 받았거나 조각이 빠졌습니다", "The file is incomplete. The download may have stopped early, or a part is missing").into());
    }
    let line = err.lines().map(str::trim).rfind(|l| l.starts_with("ERROR")).unwrap_or(t("알 수 없는 오류", "Unknown error"));
    Error::Bad(line.to_string())
}

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = r.read_to_end(&mut v);
        String::from_utf8_lossy(&v).into_owned()
    })
}

struct Listing {
    kind: String,
    items: Vec<Item>,
    names: Vec<String>,
}

fn list(file: &Path, password: Option<&str>, prog: &Progress) -> Res<Listing> {
    let mut child = start(&["l".as_ref(), "-slt".as_ref(), "--".as_ref(), file.as_os_str()], password)?;
    let out = drain(child.stdout.take().expect("연결함"));
    let err = drain(child.stderr.take().expect("연결함"));
    let status = wait(&mut child, prog)?;
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status {
        let had = password.is_some_and(|p| !p.is_empty());
        let e = explain(&format!("{out}\n{err}"), out.trim_end().ends_with("(will not be echoed):"), had);
        // 목록은 읽혔는데 끝에 군더더기가 붙은 정도면 그대로 보여 준다.
        if !matches!(e, Error::Bad(_)) || !out.contains("\n----------") {
            return Err(e);
        }
    }
    let (head, body) = out.replace("\r\n", "\n").split_once("\n----------\n").map_or_else(
        || (out.clone(), String::new()),
        |(a, b)| (a.to_string(), b.to_string()),
    );
    let kind = head.lines().rev().find_map(|l| l.strip_prefix("Type = ")).unwrap_or("").to_string();
    let mut l = Listing { kind, items: Vec::new(), names: Vec::new() };
    for block in body.split("\n\n") {
        let get = |k: &str| {
            block.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix(" = "))).unwrap_or("")
        };
        let mut raw = get("Path").to_string();
        if raw.is_empty() {
            // xz·bz2 처럼 파일 하나만 누른 형식에는 이름이 없다.
            if !block.lines().any(|l| l.starts_with("Size =")) || !l.items.is_empty() {
                continue;
            }
            raw = inner_name(file);
        }
        let dir = get("Folder") == "+" || get("Attributes").starts_with('D');
        l.names.push(raw.clone());
        l.items.push(Item {
            name: nfc(&raw.replace('\\', "/")),
            dir,
            size: get("Size").parse().unwrap_or(0),
            packed: get("Packed Size").parse().unwrap_or(0),
            encrypted: get("Encrypted") == "+",
            modified: parse_time(get("Modified")),
        });
    }
    Ok(l)
}

/// `원고.txt.xz` → `원고.txt`, `원고.txz` → `원고.tar`
fn inner_name(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ext = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if matches!(ext.as_str(), "tgz" | "txz" | "tbz" | "tbz2" | "tzst" | "tlz") {
        stem + ".tar"
    } else {
        stem
    }
}

/// 「2026-12-28 10:04:54.92」 — 이 PC 의 시간대로 적혀 있다.
fn parse_time(s: &str) -> Option<SystemTime> {
    let n: Vec<u32> = s.split(['-', ' ', ':', '.']).take(6).map_while(|p| p.parse().ok()).collect();
    if n.len() < 6 || n[0] < 1980 {
        return None;
    }
    util::from_dos((n[0] - 1980) << 25 | n[1] << 21 | n[2] << 16 | n[3] << 11 | n[4] << 5 | n[5] / 2)
}

fn wait(child: &mut Child, prog: &Progress) -> Res<bool> {
    loop {
        if let Some(s) = child.try_wait().at(Path::new("7zz.exe"))? {
            return Ok(s.code().is_some_and(|c| c <= 1));
        }
        if prog.check().is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Error::Cancelled);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

pub fn open(path: &Path, password: Option<&str>, prog: &Progress) -> Res<(Vec<Item>, Other)> {
    let l = list(path, password, prog)?;
    let packed_tar = matches!(l.kind.as_str(), "gzip" | "bzip2" | "xz" | "zstd" | "lzma" | "Z")
        && l.items.len() == 1
        && l.items[0].name.to_lowercase().ends_with(".tar");
    if packed_tar {
        let tmp = TempDir::new(&std::env::temp_dir())?;
        run_extract(path, tmp.path(), None, None, prog)?;
        if let Some(tar) = fs::read_dir(tmp.path()).at(tmp.path())?.flatten().next() {
            let l = list(&tar.path(), None, prog)?;
            return Ok((l.items, Other { file: tar.path(), names: l.names, _inner: Some(tmp) }));
        }
    }
    Ok((l.items, Other { file: path.to_path_buf(), names: l.names, _inner: None }))
}

/// 7-Zip 을 돌려 `dest` 에 푼다. 풀지 못한 것의 설명을 돌려준다.
fn run_extract(file: &Path, dest: &Path, only: Option<&Path>, password: Option<&str>, prog: &Progress) -> Res<Vec<String>> {
    let mut out_arg = std::ffi::OsString::from("-o");
    out_arg.push(dest);
    let mut args: Vec<std::ffi::OsString> =
        ["x", "-y", "-aou", "-bsp1", "-spd", "-snz"].iter().map(Into::into).collect();
    args.push(out_arg);
    if let Some(list) = only {
        let mut a = std::ffi::OsString::from("-i@");
        a.push(list);
        args.push(a);
    }
    args.push("--".into());
    args.push(file.into());
    let refs: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_os_str()).collect();
    let mut child = start(&refs, password)?;
    let err = drain(child.stderr.take().expect("연결함"));
    let mut out = child.stdout.take().expect("연결함");
    prog.total.store(100, Ordering::Relaxed);
    std::thread::scope(|s| {
        s.spawn(|| {
            // 「 37% 12 - 이름」에서 백분율만 읽는다.
            let mut b = [0u8; 4096];
            while let Ok(n) = out.read(&mut b) {
                if n == 0 {
                    break;
                }
                let t = String::from_utf8_lossy(&b[..n]);
                if let Some(i) = t.rfind('%') {
                    let d: String = t[..i].chars().rev().take_while(char::is_ascii_digit).collect();
                    if let Ok(p) = d.chars().rev().collect::<String>().parse::<u64>() {
                        prog.done.store(p.min(100), Ordering::Relaxed);
                    }
                }
            }
        });
        let ok = wait(&mut child, prog)?;
        let err = err.join().unwrap_or_default();
        if ok {
            return Ok(Vec::new());
        }
        let had = password.is_some_and(|p| !p.is_empty());
        match explain(&err, false, had) {
            Error::Bad(_) => Ok(err
                .lines()
                .filter(|l| l.starts_with("ERROR: "))
                .map(|l| l["ERROR: ".len()..].to_string())
                .collect()),
            e => Err(e),
        }
    })
}

pub fn extract(o: &Other, items: &[Item], opt: &extract::Options, prog: &Progress) -> Res<Report> {
    if opt.password.as_deref().is_none_or(str::is_empty) && items.iter().any(|i| i.encrypted) {
        return Err(Error::NeedPassword);
    }
    let tmp = TempDir::new(&opt.dest)?;
    let list = match &opt.select {
        None => None,
        Some(_) if o.names.len() == 1 => None,
        Some(s) => {
            let work = TempDir::new(&std::env::temp_dir())?;
            let p = work.path().join("list.txt");
            let text: Vec<&str> = s.iter().filter_map(|&i| o.names.get(i)).map(String::as_str).collect();
            fs::write(&p, text.join("\r\n")).at(&p)?;
            Some((work, p))
        }
    };
    let problems = run_extract(&o.file, tmp.path(), list.as_ref().map(|l| l.1.as_path()), opt.password.as_deref(), prog)?;
    let mut report = Report { files: 0, problems };
    let mut placer = Placer::new(&opt.dest, opt.conflict);
    move_all(tmp.path(), "", opt, &mut placer, &mut report)?;
    if report.files == 0 && !report.problems.is_empty() {
        return Err(Error::Bad(report.problems[0].clone()));
    }
    Ok(report)
}

/// 임시 폴더에 나온 것을 이름을 바로잡아 제자리로 옮긴다.
fn move_all(from: &Path, name: &str, opt: &extract::Options, placer: &mut Placer, report: &mut Report) -> Res<()> {
    for e in fs::read_dir(from).at(from)?.flatten() {
        let part = nfc(&e.file_name().to_string_lossy());
        let full = if name.is_empty() { part } else { format!("{name}/{part}") };
        let Some(rel) = safe_path(extract::relative(&full, &opt.strip)) else { continue };
        let kind = e.file_type().at(&e.path())?;
        if kind.is_symlink() {
            report.problems.push(crate::tf!("{full}: 다른 곳을 가리키는 링크라서 풀지 않았습니다", "{full}: skipped, a link to another place"));
        } else if kind.is_dir() {
            // 고른 폴더 자신은 만들지 않고 그 안의 것만 놓는다.
            if !(opt.strip == full || opt.strip.starts_with(&format!("{full}/"))) {
                placer.dir(&rel)?;
            }
            move_all(&e.path(), &full, opt, placer, report)?;
        } else {
            match placer.file(&rel)? {
                Some(p) => {
                    fs::rename(e.path(), &p.path).at(&p.path)?;
                    report.files += 1;
                }
                None => report.problems.push(crate::tf!("{full}: 이미 있어서 건너뛰었습니다", "{full}: skipped, already exists")),
            }
        }
    }
    Ok(())
}
