//! 다품집 엔진 — zip 만들기·풀기·고치기는 직접 하고, 다른 형식 풀기는 7-Zip 엔진에 맡긴다.

pub mod archive;
pub mod crypt;
pub mod edit;
pub mod engine;
pub mod extract;
pub mod lang;
pub mod names;
pub mod read;
pub mod util;
pub mod write;

use lang::t;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

pub type Res<T> = Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// 어느 파일에서 무슨 입출력 오류가 났는지.
    Io(PathBuf, io::Error),
    /// 압축 파일이 망가졌거나 형식에 맞지 않음.
    Bad(String),
    NeedPassword,
    WrongPassword,
    Cancelled,
    Unsupported(String),
    Exists(PathBuf),
    /// 분할 압축의 조각이 없음.
    MissingVolume(PathBuf),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(p, e) => {
                let why = match e.raw_os_error() {
                    Some(32) | Some(33) => t("다른 프로그램이 쓰고 있습니다", "in use by another program").to_string(),
                    Some(112) => t("디스크에 남은 공간이 부족합니다", "not enough disk space").to_string(),
                    Some(5) => t("접근할 권한이 없습니다", "access denied").to_string(),
                    _ => e.to_string(),
                };
                write!(f, "{}: {}", p.display(), why)
            }
            Error::Bad(s) => write!(f, "{}: {s}", t("압축 파일에 문제가 있습니다", "There is a problem with the archive")),
            Error::NeedPassword => f.write_str(t("암호가 필요합니다", "A password is required")),
            Error::WrongPassword => f.write_str(t("암호가 맞지 않습니다", "Wrong password")),
            Error::Cancelled => f.write_str(t("취소했습니다", "Cancelled")),
            Error::Unsupported(s) => write!(f, "{}: {s}", t("지원하지 않습니다", "Not supported")),
            Error::Exists(p) => write!(f, "{}: {}", t("이미 있습니다", "Already exists"), p.display()),
            Error::MissingVolume(p) => write!(f, "{}: {}", t("분할 압축의 조각이 없습니다", "A part of the split archive is missing"), p.display()),
        }
    }
}

impl std::error::Error for Error {}

pub trait At<T> {
    fn at(self, path: &Path) -> Res<T>;
}

impl<T> At<T> for io::Result<T> {
    fn at(self, path: &Path) -> Res<T> {
        self.map_err(|e| Error::Io(path.to_path_buf(), e))
    }
}

/// 창과 작업 스레드가 함께 보는 진행 상황.
#[derive(Default)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    pub cancel: AtomicBool,
    name: Mutex<String>,
}

impl Progress {
    pub fn add(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
    }
    pub fn check(&self) -> Res<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn set_name(&self, s: &str) {
        if let Ok(mut n) = self.name.lock() {
            n.clear();
            n.push_str(s);
        }
    }
    pub fn name(&self) -> String {
        self.name.lock().map(|n| n.clone()).unwrap_or_default()
    }
}

/// 압축 하나에 든 파일이나 폴더. 이름은 「/」로 나누고 한글 자모를 모은 것.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub packed: u64,
    pub encrypted: bool,
    pub modified: Option<std::time::SystemTime>,
}
