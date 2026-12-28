//! 압축 안의 파일을 열어 고칠 때 내용을 잃지 않게 지킨다.
//!
//! 연 파일은 작업 폴더에 꺼내 두고, 저장되면 먼저 「고친 사본」 폴더에 사본을 남긴다.
//! 압축에는 그 사본을 넣는다. 압축에 넣지 못하더라도 사본은 남는다.
//!
//! 작업 폴더의 모양(영어 화면이면 `work`): `작업\<시각>-<번호>\lock` 과, 연 파일마다 `<n>\f\이름`·`<n>\base`.
//! `base` 는 마지막으로 사본을 남긴 내용이다. 둘이 다르면 아직 지키지 못한 내용이 있다는 뜻이다.

use crate::lang::t;
use dapumzip_core::util::{free_name, long, stamp_text};
use dapumzip_core::{At, Res};
use std::fs::{self, File};
use std::io::Read;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

pub fn data_dir() -> PathBuf {
    std::env::var_os("DAPUMZIP_DATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("DapumZip")))
        .unwrap_or_else(|| std::env::temp_dir().join("DapumZip"))
}

/// 한국어와 영어의 폴더 이름. 영어 윈도에는 한글 경로를 읽지 못하는 옛 프로그램이 있어 폴더 이름도 다르게 둔다.
const COPIES: [&str; 2] = ["고친 사본", "Edited copies"];
const WORK: [&str; 2] = ["작업", "work"];

/// 먼저 만든 폴더가 있으면 언어를 바꾼 뒤에도 그 폴더를 계속 쓴다.
pub fn copies_name() -> &'static str {
    let now = t(COPIES[0], COPIES[1]);
    if data_dir().join(now).exists() {
        return now;
    }
    COPIES.into_iter().find(|n| data_dir().join(n).exists()).unwrap_or(now)
}

pub fn copies_dir() -> PathBuf {
    data_dir().join(copies_name())
}

fn work_dir() -> PathBuf {
    data_dir().join(t(WORK[0], WORK[1]))
}

/// 이 창이 쓰는 작업 폴더. `lock` 을 잡고 있는 동안에는 다른 창이 치우지 않는다.
pub struct Session {
    dir: PathBuf,
    lock: Option<File>,
    count: u32,
}

impl Session {
    pub fn new() -> Res<Session> {
        let dir = free_name(&long(&work_dir()).join(format!("{}-{}", stamp_text(SystemTime::now()), std::process::id())));
        fs::create_dir_all(&dir).at(&dir)?;
        let p = dir.join("lock");
        let lock = File::options().write(true).create_new(true).share_mode(0).open(&p).at(&p)?;
        Ok(Session { dir, lock: Some(lock), count: 0 })
    }

    /// 파일 하나를 꺼내 둘 빈 폴더.
    pub fn slot(&mut self) -> Res<PathBuf> {
        self.count += 1;
        let d = self.dir.join(self.count.to_string()).join("f");
        fs::create_dir_all(&d).at(&d)?;
        Ok(d)
    }

    /// 지킬 것이 남지 않은 파일만 치운다.
    pub fn close(mut self) {
        self.lock = None;
        clean(&self.dir);
    }
}

type Stamp = (SystemTime, u64);

fn stamp(p: &Path) -> Option<Stamp> {
    let m = fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

fn same(a: &Path, b: &Path) -> std::io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() {
        return Ok(false);
    }
    let (mut x, mut y) = (vec![0u8; 256 << 10], vec![0u8; 256 << 10]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

pub struct Opened {
    /// 압축 안의 이름.
    pub name: String,
    pub file: PathBuf,
    base: PathBuf,
    seen: Option<Stamp>,
    pending: Option<Stamp>,
    kept_original: bool,
    /// 사본은 남겼지만 아직 압축에 넣지 못한 것.
    pub unsaved: Option<PathBuf>,
    /// 다시 넣어 볼 때. 없으면 창을 닫을 때나 다시 저장했을 때만 해 본다.
    pub retry: Option<Instant>,
}

impl Opened {
    /// `file` 은 [`Session::slot`] 안에 막 꺼낸 파일.
    pub fn new(name: String, file: PathBuf) -> Res<Opened> {
        let base = file.parent().and_then(Path::parent).unwrap_or(Path::new(".")).join("base");
        fs::copy(&file, &base).at(&base)?;
        // 읽기 전용이면 고친 뒤 갱신하지 못한다.
        set_writable(&base);
        Ok(Opened { name, seen: stamp(&file), file, base, pending: None, kept_original: false, unsaved: None, retry: None })
    }

    /// 저장된 것이 있으면 사본을 남기고 그 경로를 돌려준다. 1초쯤마다 부른다.
    /// `last` 면 쓰기가 끝났는지 한 번 더 기다리지 않는다(창을 닫을 때).
    pub fn check(&mut self, last: bool) -> Res<Option<PathBuf>> {
        let now = stamp(&self.file);
        if now.is_none() || now == self.seen {
            return Ok(None);
        }
        // 크기와 시각이 두 번 같아야 다 쓴 것으로 본다. 비우고 다시 쓰는 중일 수도 있다.
        if now.is_some_and(|s| s.1 == 0) || (!last && self.pending != now) {
            self.pending = now;
            return Ok(None);
        }
        match same(&self.file, &self.base) {
            Ok(true) => {
                self.seen = now;
                return Ok(None);
            }
            Ok(false) => {}
            // 쓰는 프로그램이 잡고 있으면 다음에 다시 본다.
            Err(_) => return Ok(None),
        }
        let copies = long(&copies_dir());
        fs::create_dir_all(&copies).at(&copies)?;
        let name = self.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let head = stamp_text(SystemTime::now());
        let copy = free_name(&copies.join(format!("{head} {name}")));
        if fs::copy(&self.file, &copy).is_err() || stamp(&self.file) != now {
            // 베끼는 동안 또 바뀌었다. 반쪽 사본은 남기지 않는다.
            let _ = fs::remove_file(&copy);
            self.pending = None;
            return Ok(None);
        }
        set_writable(&copy);
        if !self.kept_original {
            let old = free_name(&copies.join(format!("{head} ({}) {name}", t("고치기 전", "before editing"))));
            fs::copy(&self.base, &old).at(&old)?;
            self.kept_original = true;
        }
        fs::copy(&copy, &self.base).at(&self.base)?;
        self.seen = now;
        Ok(Some(copy))
    }

    /// 다른 프로그램이 아직 이 파일을 열어 두었는지.
    pub fn in_use(&self) -> bool {
        File::options()
            .read(true)
            .share_mode(0)
            .open(&self.file)
            .is_err_and(|e| e.raw_os_error() == Some(32))
    }
}

fn set_writable(p: &Path) {
    if let Ok(m) = fs::metadata(p) {
        let mut a = m.permissions();
        if a.readonly() {
            #[allow(clippy::permissions_set_readonly_false)]
            a.set_readonly(false);
            let _ = fs::set_permissions(p, a);
        }
    }
}

/// 작업 폴더 하나를 치운다. 지키지 못한 내용이 있거나 아직 열려 있으면 그대로 둔다.
fn clean(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for slot in rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let base = slot.join("base");
        let files: Vec<PathBuf> = fs::read_dir(slot.join("f")).into_iter().flatten().flatten().map(|e| e.path()).collect();
        let safe = files.iter().all(|f| {
            let free = File::options().read(true).share_mode(0).open(f).is_ok();
            // 프로그램이 옆에 만든 임시 파일도 지키지 못한 것으로 본다.
            free && same(f, &base).unwrap_or(false)
        });
        if safe {
            for f in &files {
                set_writable(f);
                let _ = fs::remove_file(f);
            }
            let _ = fs::remove_dir(slot.join("f"));
            let _ = fs::remove_file(&base);
            let _ = fs::remove_dir(&slot);
        }
    }
    // 비지 않았으면 지워지지 않는다. 남은 것은 다음에 켤 때 살핀다.
    if fs::read_dir(dir).is_ok_and(|mut d| d.all(|e| e.is_ok_and(|e| e.file_name() == "lock"))) {
        let _ = fs::remove_file(dir.join("lock"));
        let _ = fs::remove_dir(dir);
    }
}

/// 지난번에 지키지 못하고 끝난 파일을 「고친 사본」으로 옮겨 담고 그 목록을 돌려준다.
pub fn recover() -> Vec<PathBuf> {
    let mut saved = Vec::new();
    // 언어를 바꾸기 전에 남은 것도 살린다.
    let all = WORK.iter().filter_map(|n| fs::read_dir(long(&data_dir().join(n))).ok()).flatten();
    for dir in all.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let lock = dir.join("lock");
        if lock.exists() && File::options().write(true).share_mode(0).open(&lock).is_err() {
            continue; // 다른 창이 쓰는 중
        }
        for slot in fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            let base = slot.join("base");
            for f in fs::read_dir(slot.join("f")).into_iter().flatten().flatten().map(|e| e.path()) {
                if !base.exists() || same(&f, &base).unwrap_or(true) || fs::metadata(&f).map_or(0, |m| m.len()) == 0 {
                    continue;
                }
                let copies = long(&copies_dir());
                let _ = fs::create_dir_all(&copies);
                let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let when = fs::metadata(&f).and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
                let to = free_name(&copies.join(format!("{} ({}) {name}", stamp_text(when), t("되살림", "recovered"))));
                if fs::copy(&f, &to).is_ok() {
                    // 옮긴 것은 지운다. 그대로 두면 켤 때마다 또 옮긴다. 아직 열려 있으면 다음에 다시 살핀다.
                    if File::options().read(true).share_mode(0).open(&f).is_ok() {
                        set_writable(&f);
                        let _ = fs::remove_file(&f);
                    } else if !f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("~$")) {
                        let _ = fs::copy(&f, &base);
                    }
                    saved.push(to);
                }
            }
        }
        clean(&dir);
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 환경 변수를 함께 쓰므로 한 시험 안에서 차례로 본다.
    #[test]
    fn keeps_every_saved_version() {
        let root = std::env::temp_dir().join(format!("dapumzip-watch-{}", std::process::id()));
        std::env::set_var("DAPUMZIP_DATA", &root);
        let names = || -> Vec<String> {
            let mut v: Vec<_> = fs::read_dir(copies_dir()).into_iter().flatten().flatten()
                .map(|e| fs::read_to_string(e.path()).unwrap()).collect();
            v.sort();
            v
        };
        let mut s = Session::new().unwrap();
        let f = s.slot().unwrap().join("원고.hwp");
        fs::write(&f, "처음").unwrap();
        let mut o = Opened::new("폴더/원고.hwp".into(), f.clone()).unwrap();
        assert!(o.check(false).unwrap().is_none());

        fs::write(&f, "고친 것 1").unwrap();
        assert!(o.check(false).unwrap().is_none(), "한 번 더 기다려야 한다");
        let c = o.check(false).unwrap().expect("사본");
        assert_eq!(fs::read_to_string(&c).unwrap(), "고친 것 1");
        assert_eq!(names(), ["고친 것 1", "처음"]);
        assert!(o.check(true).unwrap().is_none(), "같은 내용은 다시 남기지 않는다");

        // 비워진 파일은 저장으로 보지 않는다.
        fs::write(&f, "").unwrap();
        assert!(o.check(true).unwrap().is_none());

        // 쓰는 프로그램이 잡고 있으면 기다렸다가, 놓으면 남긴다.
        fs::write(&f, "고친 것 두 번째").unwrap();
        let hold = File::options().read(true).write(true).share_mode(0).open(&f).unwrap();
        assert!(o.in_use());
        assert!(o.check(true).unwrap().is_none());
        drop(hold);
        assert!(!o.in_use());
        assert!(o.check(true).unwrap().is_some());
        assert_eq!(names().len(), 3);

        // 지키지 못한 채 끝나면 치우지 않고, 다음에 켤 때 살려 낸다.
        fs::write(&f, "마지막에 고친 것").unwrap();
        s.close();
        assert!(f.exists());
        let r = recover();
        assert_eq!(r.len(), 1);
        assert_eq!(fs::read_to_string(&r[0]).unwrap(), "마지막에 고친 것");
        assert!(!f.exists());
        assert!(recover().is_empty());
        assert_eq!(names().len(), 4);

        // 옆에 남은 다른 파일이 있어도 한 번만 옮긴다.
        let mut s = Session::new().unwrap();
        let f = s.slot().unwrap().join("원고.hwp");
        fs::write(&f, "처음").unwrap();
        let _o = Opened::new("원고.hwp".into(), f.clone()).unwrap();
        fs::write(&f, "지키지 못한 것").unwrap();
        fs::write(f.with_file_name("~$원고.hwp"), "임시").unwrap();
        s.close();
        assert_eq!(recover().len(), 2);
        assert!(recover().is_empty());

        for e in fs::read_dir(copies_dir()).unwrap().flatten() {
            fs::remove_file(e.path()).unwrap();
        }
        let _ = fs::remove_dir(copies_dir());
        let _ = fs::remove_dir(work_dir());
        fs::remove_dir(&root).unwrap();
    }
}
