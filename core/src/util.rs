//! 윈도와 맞닿는 자잘한 것 — 긴 경로, 시각, 디스크 공간, 내려받은 파일 표시.

use std::ffi::OsStr;
use std::fs;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, ReplaceFileW};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TzSpecificLocalTimeToSystemTime,
};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

/// 260자가 넘는 경로도 다룰 수 있게 `\\?\` 를 붙인다.
pub fn long(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let s = abs.as_os_str().to_string_lossy();
    if s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        abs
    } else if let Some(rest) = s.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{rest}"))
    } else {
        PathBuf::from(format!(r"\\?\{s}"))
    }
}

/// 이미 있으면 「이름 (2)」처럼 비어 있는 이름을 찾는다.
pub fn free_name(path: &Path) -> PathBuf {
    if fs::symlink_metadata(long(path)).is_err() {
        return path.to_path_buf();
    }
    let is_dir = path.is_dir();
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && !is_dir => (&name[..i], &name[i..]),
        _ => (&name[..], ""),
    };
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| fs::symlink_metadata(long(p)).is_err())
        .expect("끝없는 이름")
}

const TICKS_1970: u64 = 116_444_736_000_000_000;

fn to_filetime(t: SystemTime) -> FILETIME {
    let ticks = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => TICKS_1970 + d.as_nanos() as u64 / 100,
        Err(e) => TICKS_1970.saturating_sub(e.duration().as_nanos() as u64 / 100),
    };
    FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 }
}

fn from_filetime(f: FILETIME) -> SystemTime {
    let ticks = (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
    if ticks >= TICKS_1970 {
        UNIX_EPOCH + Duration::from_nanos((ticks - TICKS_1970).saturating_mul(100))
    } else {
        UNIX_EPOCH
    }
}

/// 이 PC 의 시간대로 본 연·월·일·시·분·초.
pub fn local(t: SystemTime) -> SYSTEMTIME {
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut loc: SYSTEMTIME = std::mem::zeroed();
        FileTimeToSystemTime(&to_filetime(t), &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut loc);
        loc
    }
}

pub fn to_dos(t: SystemTime) -> u32 {
    let l = local(t);
    if l.wYear < 1980 {
        return 0x0021_0000;
    }
    let y = (l.wYear as u32 - 1980).min(127);
    y << 25
        | (l.wMonth as u32) << 21
        | (l.wDay as u32) << 16
        | (l.wHour as u32) << 11
        | (l.wMinute as u32) << 5
        | (l.wSecond as u32) / 2
}

pub fn from_dos(d: u32) -> Option<SystemTime> {
    unsafe {
        let mut loc: SYSTEMTIME = std::mem::zeroed();
        loc.wYear = (1980 + (d >> 25)) as u16;
        loc.wMonth = (d >> 21 & 15) as u16;
        loc.wDay = (d >> 16 & 31) as u16;
        loc.wHour = (d >> 11 & 31) as u16;
        loc.wMinute = (d >> 5 & 63) as u16;
        loc.wSecond = ((d & 31) * 2) as u16;
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut ft: FILETIME = std::mem::zeroed();
        if TzSpecificLocalTimeToSystemTime(std::ptr::null(), &loc, &mut utc) == 0
            || SystemTimeToFileTime(&utc, &mut ft) == 0
        {
            return None;
        }
        Some(from_filetime(ft))
    }
}

pub fn from_unix(s: i64) -> SystemTime {
    if s >= 0 {
        UNIX_EPOCH + Duration::from_secs(s as u64)
    } else {
        UNIX_EPOCH
    }
}

/// 「2026-12-28 15:30」
pub fn time_text(t: SystemTime) -> String {
    let l = local(t);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute)
}

/// 파일 이름에 넣을 수 있는 시각 「2026-12-28 153012」
pub fn stamp_text(t: SystemTime) -> String {
    let l = local(t);
    format!(
        "{:04}-{:02}-{:02} {:02}{:02}{:02}",
        l.wYear, l.wMonth, l.wDay, l.wHour, l.wMinute, l.wSecond
    )
}

pub fn free_space(dir: &Path) -> Option<u64> {
    let mut free = 0u64;
    let w = wide(dir);
    let ok = unsafe {
        GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(free)
}

/// 새 파일을 다 쓴 뒤 옛 파일과 한 번에 바꾼다. 실패하면 옛 파일은 그대로다.
pub fn replace_file(old: &Path, new: &Path) -> std::io::Result<()> {
    let (o, n) = (wide(long(old)), wide(long(new)));
    let ok = unsafe {
        ReplaceFileW(o.as_ptr(), n.as_ptr(), std::ptr::null(), 0, std::ptr::null(), std::ptr::null())
    };
    if ok != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// 인터넷에서 받은 압축이면 그 표시(Zone.Identifier)를 읽는다.
pub fn web_mark(archive: &Path) -> Option<Vec<u8>> {
    let mut p = long(archive).into_os_string();
    p.push(":Zone.Identifier");
    fs::read(p).ok().filter(|b| b.len() < 65536)
}

/// 실행되거나 매크로를 담을 수 있는 파일에만 표시를 옮긴다.
pub fn needs_mark(name: &str) -> bool {
    const EXT: &str = " exe dll com scr msi msp msix appx bat cmd ps1 psm1 vbs vbe js jse wsf wsh hta \
        lnk url reg inf cpl jar py pyw chm iso img vhd vhdx doc docm docx xls xlsm xlsx xlsb ppt pptm \
        pptx hwp hwpx pdf rtf one zip 7z rar ";
    name.rsplit_once('.')
        .is_some_and(|(_, e)| EXT.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

pub fn set_mark(file: &Path, mark: &[u8]) {
    let mut p = file.as_os_str().to_owned();
    p.push(":Zone.Identifier");
    let _ = fs::write(p, mark);
}

pub fn size_text(n: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n}B")
    } else if v >= 100.0 {
        format!("{v:.0}{}", U[i])
    } else {
        format!("{v:.1}{}", U[i])
    }
}

/// 창이 가려지면 윈도가 느린 코어로 보내 몇 배 느려진다. 일하는 동안에는 그러지 않게 한다.
pub fn full_speed() {
    use windows_sys::Win32::System::Threading::*;
    let s = PROCESS_POWER_THROTTLING_STATE {
        Version: 1,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    unsafe { SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, &s as *const _ as _, 12) };
}
