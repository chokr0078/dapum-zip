//! 형식에 상관없이 압축 하나를 다루는 겉면. 창과 메뉴는 이것만 쓴다.

use crate::lang::t;
use crate::engine::{self, Other};
use crate::extract::{self, Report};
use crate::read::{main_volume, Zip};
use crate::util::long;
use crate::write::Input;
use crate::{edit, At, Error, Item, Progress, Res};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct Archive {
    pub path: PathBuf,
    pub items: Vec<Item>,
    kind: Kind,
}

enum Kind {
    Zip(Zip),
    Other(Other),
    /// 고치는 동안에는 파일을 놓아 준다.
    Closed,
}

fn looks_like_zip(path: &Path) -> Res<bool> {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ext == "zip" {
        return Ok(true);
    }
    let mut h = [0u8; 4];
    let mut f = File::open(long(path)).at(path)?;
    Ok(f.read_exact(&mut h).is_ok() && matches!(&h, b"PK\x03\x04" | b"PK\x05\x06"))
}

impl Archive {
    pub fn open(path: &Path, password: Option<&str>, prog: &Progress) -> Res<Archive> {
        let path = main_volume(path);
        if looks_like_zip(&path)? {
            match Zip::open(&path) {
                Ok(z) if z.is_simple() => {
                    return Ok(Archive { items: z.items(), path, kind: Kind::Zip(z) });
                }
                Ok(_) => {}
                // 조각이 없거나 읽지 못하는 것은 다른 엔진으로도 되지 않는다.
                Err(e @ (Error::MissingVolume(_) | Error::Io(..))) => return Err(e),
                // 목록이 망가진 zip 은 7-Zip 이 앞에서부터 읽어 살려 낼 수 있다.
                Err(first) => {
                    return match engine::open(&path, password, prog) {
                        Ok((items, o)) if !items.is_empty() => Ok(Archive { path, items, kind: Kind::Other(o) }),
                        _ => Err(first),
                    }
                }
            }
        }
        let (items, o) = engine::open(&path, password, prog)?;
        Ok(Archive { path, items, kind: Kind::Other(o) })
    }

    pub fn is_locked(&self) -> bool {
        self.items.iter().any(|i| i.encrypted)
    }

    /// 고칠 수 없으면 그 이유.
    pub fn why_read_only(&self) -> Option<&'static str> {
        match &self.kind {
            Kind::Zip(z) => edit::why_not(z),
            _ => Some(t("zip 이 아닌 압축은 풀기만 됩니다", "only zip archives can be edited")),
        }
    }

    pub fn extract(&self, opt: &extract::Options, prog: &Progress) -> Res<Report> {
        match &self.kind {
            Kind::Zip(z) => extract::extract_zip(z, opt, prog),
            Kind::Other(o) => engine::extract(o, &self.items, opt, prog),
            Kind::Closed => Err(Error::Bad(t("압축이 닫혀 있습니다", "The archive is closed").into())),
        }
    }

    /// 파일 하나만 `dir` 에 꺼내고 그 경로를 돌려준다.
    pub fn take_out(&self, index: usize, dir: &Path, password: Option<&str>, prog: &Progress) -> Res<PathBuf> {
        let item = self.items.get(index).ok_or_else(|| Error::Bad(t("없는 항목입니다", "No such item").into()))?;
        let (parent, name) = item.name.rsplit_once('/').unwrap_or(("", &item.name));
        let mut opt = extract::Options::to(dir);
        opt.password = password.map(str::to_owned);
        opt.select = Some([index].into());
        opt.strip = parent.to_string();
        let report = self.extract(&opt, prog)?;
        if report.files != 1 {
            return Err(Error::Bad(report.problems.into_iter().next().unwrap_or_else(|| t("꺼내지 못했습니다", "Could not extract it").into())));
        }
        let safe = crate::names::safe_path(name).ok_or_else(|| Error::Bad(t("이름이 이상합니다", "Invalid name").into()))?;
        Ok(dir.join(safe))
    }

    /// 넣고 뺀 다음 목록을 다시 읽는다.
    pub fn update(&mut self, remove: &[String], add: &[Input], password: Option<&str>, prog: &Progress) -> Res<()> {
        if let Some(why) = self.why_read_only() {
            return Err(Error::Unsupported(why.into()));
        }
        self.kind = Kind::Closed;
        let done = edit::update(&self.path, remove, add, password, prog);
        // 실패했어도 옛 압축은 그대로 있으므로 다시 연다.
        let again = self.reload(password);
        done.and(again)
    }

    pub fn reload(&mut self, password: Option<&str>) -> Res<()> {
        *self = Archive::open(&self.path, password, &Progress::default())?;
        Ok(())
    }

    /// 맨 위에 있는 것이 폴더 하나뿐이면 그 이름.
    pub fn single_root(&self) -> Option<&str> {
        let first = self.items.first()?.name.split('/').next()?;
        let same = self.items.iter().all(|i| match i.name.split_once('/') {
            Some((top, _)) => top == first,
            None => i.dir && i.name == first,
        });
        same.then_some(first)
    }
}

/// 압축 이름에서 폴더 이름을 만든다. `원고.tar.gz` → `원고`
pub fn folder_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut s = name.as_str();
    for _ in 0..2 {
        let Some((stem, ext)) = s.rsplit_once('.') else { break };
        let ext = ext.to_lowercase();
        let known = " zip 7z rar tar gz tgz bz2 tbz2 xz txz zst tzst lzh lha iso cab arj 001 zipx jar ".contains(&format!(" {ext} "));
        if stem.is_empty() || !known {
            break;
        }
        s = stem;
    }
    if let Some((stem, part)) = s.rsplit_once('.') {
        if part.len() > 4 && part.to_lowercase().starts_with("part") && part[4..].bytes().all(|b| b.is_ascii_digit()) {
            s = stem;
        }
    }
    let s = s.trim_end_matches([' ', '.']);
    if s.is_empty() || s == name {
        crate::tf!("{name} 풀기", "{name} extracted")
    } else {
        s.to_string()
    }
}
