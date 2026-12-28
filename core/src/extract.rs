//! 풀기 — 압축에서 나온 것을 디스크에 놓는 일은 모두 여기서 한다.

use crate::names::safe_path;
use crate::read::Zip;
use crate::util::{self, free_name, long};
use crate::write::thread_count;
use crate::{At, Error, Item, Progress, Res};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

/// 같은 이름의 파일이 이미 있을 때.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Conflict {
    Overwrite,
    /// 「이름 (2)」로 둘 다 남긴다.
    KeepBoth,
    Skip,
}

pub struct Options {
    pub dest: PathBuf,
    pub conflict: Conflict,
    pub password: Option<String>,
    /// 풀 항목의 번호. 없으면 모두.
    pub select: Option<HashSet<usize>>,
    /// 이름 앞에서 뺄 폴더(「가/나」). 그 폴더 안에서 고른 것을 풀 때 쓴다.
    pub strip: String,
    pub threads: usize,
}

impl Options {
    pub fn to(dest: impl Into<PathBuf>) -> Options {
        Options {
            dest: dest.into(),
            conflict: Conflict::KeepBoth,
            password: None,
            select: None,
            strip: String::new(),
            threads: 0,
        }
    }
}

#[derive(Default, Debug)]
pub struct Report {
    pub files: usize,
    /// 풀지 못했거나 건너뛴 것과 그 이유.
    pub problems: Vec<String>,
}

/// 풀 때 이미 있는 파일과 겹치는 수. 미리 물어보려고 쓴다.
pub fn conflicts(items: &[Item], opt: &Options) -> usize {
    let dest = long(&opt.dest);
    if !dest.exists() {
        return 0;
    }
    items
        .iter()
        .enumerate()
        .filter(|(i, e)| !e.dir && opt.select.as_ref().is_none_or(|s| s.contains(i)))
        .filter_map(|(_, e)| safe_path(relative(&e.name, &opt.strip)))
        .filter(|rel| fs::symlink_metadata(dest.join(rel)).is_ok())
        .count()
}

pub(crate) fn relative<'a>(name: &'a str, strip: &str) -> &'a str {
    if strip.is_empty() {
        return name;
    }
    name.strip_prefix(strip).and_then(|r| r.strip_prefix('/')).unwrap_or(name)
}

/// 어디에 놓을지 정한다. 한 압축 안에 이름이 겹치는 파일도 서로 덮지 않는다.
pub(crate) struct Placer {
    dest: PathBuf,
    conflict: Conflict,
    used: HashSet<String>,
    dirs: HashSet<PathBuf>,
}

pub(crate) struct Place {
    pub path: PathBuf,
    /// 이미 있는 파일을 바꾼다.
    pub replace: bool,
}

impl Placer {
    pub fn new(dest: &Path, conflict: Conflict) -> Placer {
        Placer { dest: long(dest), conflict, used: HashSet::new(), dirs: HashSet::new() }
    }

    pub fn dir(&mut self, rel: &str) -> Res<()> {
        let p = self.dest.join(rel);
        self.make(&p)
    }

    fn make(&mut self, p: &Path) -> Res<()> {
        if !self.dirs.contains(p) {
            fs::create_dir_all(p).at(p)?;
            self.dirs.insert(p.to_path_buf());
        }
        Ok(())
    }

    /// `None` 이면 건너뛴다.
    pub fn file(&mut self, rel: &str) -> Res<Option<Place>> {
        let mut path = self.dest.join(rel);
        if let Some(parent) = path.parent() {
            self.make(&parent.to_path_buf())?;
        }
        let key = |p: &Path| p.to_string_lossy().to_lowercase();
        let twice = self.used.contains(&key(&path));
        let mut replace = false;
        if twice || fs::symlink_metadata(&path).is_ok() {
            match self.conflict {
                Conflict::Skip if !twice => return Ok(None),
                Conflict::Overwrite if !twice && !path.is_dir() => replace = true,
                _ => {
                    // 디스크에 있는 이름뿐 아니라 곧 만들 이름과도 겹치지 않아야 한다.
                    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                    let mut n = 2;
                    loop {
                        path.set_file_name(format!("{stem} ({n}){ext}"));
                        if !self.used.contains(&key(&path)) && fs::symlink_metadata(&path).is_err() {
                            break;
                        }
                        n += 1;
                    }
                }
            }
        }
        self.used.insert(key(&path));
        Ok(Some(Place { path, replace }))
    }
}

pub fn extract_zip(zip: &Zip, opt: &Options, prog: &Progress) -> Res<Report> {
    let mut report = Report::default();
    let mut jobs: Vec<(usize, Place)> = Vec::new();
    let mut total = 0u64;
    let chosen = |i: usize| opt.select.as_ref().is_none_or(|s| s.contains(&i));
    for (_, e) in zip.entries.iter().enumerate().filter(|(i, _)| chosen(*i)) {
        if !e.dir {
            total = total.saturating_add(e.size);
        }
        if e.encrypted && opt.password.as_deref().is_none_or(str::is_empty) {
            return Err(Error::NeedPassword);
        }
    }
    // 만들어질 크기를 먼저 보고, 자리가 없으면 시작하지 않는다.
    fs::create_dir_all(long(&opt.dest)).at(&opt.dest)?;
    if let Some(free) = util::free_space(&opt.dest) {
        if total > free {
            return Err(Error::Unsupported(crate::tf!(
                "푼 크기({})가 디스크에 남은 공간({})보다 큽니다",
                "The extracted size ({}) is larger than the free disk space ({})",
                util::size_text(total),
                util::size_text(free)
            )));
        }
    }
    // 암호가 틀리면 아무것도 만들기 전에 알려 준다.
    if let Some((_, e)) = zip.entries.iter().enumerate().find(|(i, e)| chosen(*i) && e.encrypted) {
        zip.reader(e, opt.password.as_deref())?;
    }
    prog.total.store(total, Ordering::Relaxed);
    let mut placer = Placer::new(&opt.dest, opt.conflict);
    for (i, e) in zip.entries.iter().enumerate().filter(|(i, _)| chosen(*i)) {
        let Some(rel) = safe_path(relative(&e.name, &opt.strip)) else {
            report.problems.push(crate::tf!("{}: 위험한 경로라서 풀지 않았습니다", "{}: skipped, unsafe path", e.name));
            continue;
        };
        if e.symlink {
            report.problems.push(crate::tf!("{}: 다른 파일을 가리키는 링크라서 풀지 않았습니다", "{}: skipped, a link to another file", e.name));
        } else if e.dir {
            placer.dir(&rel)?;
        } else {
            match placer.file(&rel) {
                Ok(Some(p)) => jobs.push((i, p)),
                Ok(None) => {
                    prog.add(e.size);
                    report.problems.push(crate::tf!("{}: 이미 있어서 건너뛰었습니다", "{}: skipped, already exists", e.name));
                }
                Err(err) => {
                    prog.add(e.size);
                    report.problems.push(err.to_string());
                }
            }
        }
    }
    let mark = util::web_mark(&zip.path);
    let next = AtomicUsize::new(0);
    let problems = Mutex::new(Vec::new());
    let fatal: Mutex<Option<Error>> = Mutex::new(None);
    let n = thread_count(opt.threads).min(16).min(jobs.len().max(1));
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                let mut buf = vec![0u8; 256 << 10];
                loop {
                    let Some((i, place)) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let e = &zip.entries[*i];
                    if prog.check().is_err() || fatal.lock().is_ok_and(|f| f.is_some()) {
                        break;
                    }
                    prog.set_name(&e.name);
                    let result = zip.reader(e, opt.password.as_deref()).and_then(|mut r| {
                        let mark = mark.as_deref().filter(|_| util::needs_mark(&e.name));
                        put(&mut *r, place, e.size, e.modified, e.attr, mark, &mut buf, prog)
                    });
                    match result {
                        Ok(()) => {}
                        Err(Error::Cancelled) => break,
                        // 자리가 없으면 나머지도 풀 수 없다.
                        Err(Error::Io(p, err)) if err.raw_os_error() == Some(112) => {
                            if let Ok(mut f) = fatal.lock() {
                                *f = Some(Error::Io(p, err));
                            }
                        }
                        Err(err) => {
                            if let Ok(mut p) = problems.lock() {
                                p.push(format!("{}: {}", e.name, reason(&err)));
                            }
                        }
                    }
                }
            });
        }
    });
    if let Some(e) = fatal.into_inner().ok().flatten() {
        return Err(e);
    }
    prog.check()?;
    let bad = problems.into_inner().unwrap_or_default();
    report.files = jobs.len() - bad.len();
    report.problems.extend(bad);
    Ok(report)
}

fn reason(e: &Error) -> String {
    match e {
        Error::Io(_, io) if io.kind() == std::io::ErrorKind::InvalidData => io.to_string(),
        e => e.to_string(),
    }
}

/// 파일 하나를 쓴다. 잘못되면 만들던 것을 치우고, 바꾸려던 옛 파일은 그대로 둔다.
#[allow(clippy::too_many_arguments)]
pub(crate) fn put(
    r: &mut dyn Read,
    place: &Place,
    size: u64,
    modified: Option<SystemTime>,
    attr: u32,
    mark: Option<&[u8]>,
    buf: &mut [u8],
    prog: &Progress,
) -> Res<()> {
    let tmp = if place.replace {
        let name = place.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        free_name(&place.path.with_file_name(format!("~{name}.dapumzip-tmp")))
    } else {
        place.path.clone()
    };
    let mut f = File::options().write(true).create_new(true).share_mode(1).open(&tmp).at(&tmp)?;
    let mut work = || -> Res<()> {
        if size > 8 << 20 {
            // 미리 자리를 잡아 두면 조각나지 않는다.
            let _ = f.set_len(size);
        }
        loop {
            // 작은 파일도 한 번에 쓰도록 버퍼를 채운다.
            let mut n = 0;
            while n < buf.len() {
                let got = r.read(&mut buf[n..]).at(&tmp)?;
                if got == 0 {
                    break;
                }
                n += got;
            }
            f.write_all(&buf[..n]).at(&tmp)?;
            prog.add(n as u64);
            prog.check()?;
            if n < buf.len() {
                break;
            }
        }
        // 표시를 붙이면 고친 시각이 바뀌므로 시각보다 먼저 한다.
        if let Some(m) = mark {
            util::set_mark(&tmp, m);
        }
        if let Some(t) = modified {
            let _ = f.set_modified(t);
        }
        Ok(())
    };
    let result = work();
    drop(f);
    let result = result.and_then(|()| {
        if place.replace {
            fs::rename(&tmp, &place.path).at(&place.path)?;
        }
        Ok(())
    });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if attr & 3 != 0 {
        let w = util::wide(&place.path);
        unsafe { windows_sys::Win32::Storage::FileSystem::SetFileAttributesW(w.as_ptr(), attr & 0x23) };
    }
    result
}
