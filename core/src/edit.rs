//! 압축 고치기 — 넣기·바꾸기·지우기.
//!
//! 옛 파일에는 손대지 않고 옆에 새 zip 을 다 쓴 다음, 다시 열어 확인하고 나서 한 번에 바꾼다.
//! 도중에 꺼지거나 실패해도 옛 압축은 그대로 남는다.

use crate::lang::t;
use crate::read::Zip;
use crate::util;
use crate::write::{Input, Options, Record, Writer};
use crate::{At, Error, Progress, Res};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

/// 이 zip 을 고칠 수 있는지, 없다면 왜 그런지.
pub fn why_not(zip: &Zip) -> Option<&'static str> {
    if zip.is_split() {
        return Some(t("나눠진 압축은 고칠 수 없습니다", "split archives cannot be edited"));
    }
    let mut head = [0u8; 2];
    if zip.read_exact_at(&mut head, 0).is_err() || &head != b"PK" {
        return Some(t("실행 파일로 된 압축은 고칠 수 없습니다", "self-extracting archives cannot be edited"));
    }
    None
}

/// `remove` 의 이름(폴더면 그 안까지)을 빼고 `add` 를 넣는다. 같은 이름이 있으면 바꾼다.
pub fn update(path: &Path, remove: &[String], add: &[Input], password: Option<&str>, prog: &Progress) -> Res<()> {
    let zip = Zip::open(path)?;
    if let Some(why) = why_not(&zip) {
        return Err(Error::Unsupported(why.into()));
    }
    let new: HashSet<String> = add.iter().map(|i| i.name.to_lowercase()).collect();
    let gone = |name: &str| {
        new.contains(&name.to_lowercase())
            || remove.iter().any(|r| name == r || name.strip_prefix(r.as_str()).is_some_and(|x| x.starts_with('/')))
    };
    let locked = zip.entries.iter().any(|e| e.encrypted);
    if locked && !add.is_empty() {
        // 잠긴 압축에 넣는 파일도 같은 암호로 잠근다. 틀린 암호로 섞이지 않게 먼저 확인한다.
        let e = zip.entries.iter().find(|e| e.encrypted).expect("방금 찾음");
        zip.reader(e, password)?;
    }
    let kept: Vec<_> = zip.entries.iter().filter(|e| !gone(&e.name)).collect();
    let bytes = kept.iter().map(|e| e.packed).sum::<u64>() + add.iter().map(|i| i.size).sum::<u64>();
    prog.total.store(bytes, std::sync::atomic::Ordering::Relaxed);
    if let Some(free) = path.parent().and_then(util::free_space) {
        if free < bytes {
            return Err(Error::Unsupported(t("새 압축을 쓸 만큼 디스크에 공간이 없습니다", "Not enough disk space to write the new archive").into()));
        }
    }

    let mut w = Writer::new(path, None)?;
    let mut buf = vec![0u8; 4 << 20];
    for e in &kept {
        prog.set_name(&e.name);
        let mut at = zip.data_start(e)?;
        let mut r = e.record.clone();
        let old_lock = e.encrypted && r.method != 99;
        if !old_lock {
            r.flags &= !8;
        }
        r.local_extra = for_local(&r.extra);
        let wide = r.size.max(r.packed) >= 0xFFFF_FFFF;
        w.begin(&mut r, wide)?;
        let mut left = r.packed;
        while left > 0 {
            prog.check()?;
            let n = left.min(buf.len() as u64) as usize;
            zip.read_exact_at(&mut buf[..n], at)?;
            w.raw(&buf[..n])?;
            prog.add(n as u64);
            at += n as u64;
            left -= n as u64;
        }
        if r.flags & 8 != 0 {
            w.raw(&descriptor(&r, wide))?;
        }
        w.end(r);
    }
    let opt = Options { password: password.filter(|_| locked).map(str::to_owned), ..Default::default() };
    let refs: Vec<&Input> = add.iter().collect();
    let skipped = w.add(&refs, &opt, prog)?;
    if let Some(s) = skipped.into_iter().next() {
        return Err(Error::Bad(crate::tf!("넣지 못했습니다 — {s}", "Could not add — {s}")));
    }
    let tmp = w.finish_unnamed(&zip.comment)?;
    let done = verify(&tmp, kept.len() + add.len(), &new, password).and_then(|()| {
        drop(zip);
        util::replace_file(path, &tmp).at(path)
    });
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn verify(tmp: &Path, count: usize, new: &HashSet<String>, password: Option<&str>) -> Res<()> {
    let bad = |s: &str| Error::Bad(crate::tf!("새 압축을 확인하지 못해 옛 압축을 그대로 두었습니다 — {s}", "Could not verify the new archive, so the old one was kept — {s}"));
    let zip = Zip::open(tmp).map_err(|e| bad(&e.to_string()))?;
    if zip.entries.len() != count {
        return Err(bad(t("파일 수가 다릅니다", "the number of files differs")));
    }
    let mut buf = vec![0u8; 256 << 10];
    for e in &zip.entries {
        zip.data_start(e).map_err(|e| bad(&e.to_string()))?;
        if !e.dir && new.contains(&e.name.to_lowercase()) {
            let mut r = zip.reader(e, password)?;
            while r.read(&mut buf).map_err(|x| bad(&x.to_string()))? > 0 {}
        }
    }
    Ok(())
}

/// 끝 목록의 덧붙임 가운데 앞머리에도 그대로 쓸 수 있는 것만 고른다.
fn for_local(extra: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= extra.len() {
        let id = u16::from_le_bytes([extra[i], extra[i + 1]]);
        let len = u16::from_le_bytes([extra[i + 2], extra[i + 3]]) as usize;
        let Some(d) = extra.get(i + 4..i + 4 + len) else { break };
        if matches!(id, 0x9901 | 0x7075) || (id == 0x5455 && len == 5 && d[0] == 1) {
            out.extend_from_slice(&extra[i..i + 4 + len]);
        }
        i += 4 + len;
    }
    out
}

fn descriptor(r: &Record, wide: bool) -> Vec<u8> {
    let mut v = b"PK\x07\x08".to_vec();
    v.extend_from_slice(&r.crc.to_le_bytes());
    if wide {
        v.extend_from_slice(&r.packed.to_le_bytes());
        v.extend_from_slice(&r.size.to_le_bytes());
    } else {
        v.extend_from_slice(&(r.packed as u32).to_le_bytes());
        v.extend_from_slice(&(r.size as u32).to_le_bytes());
    }
    v
}
