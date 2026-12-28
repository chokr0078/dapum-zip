//! zip 읽기 — 끝에 있는 목록을 읽고, 파일 하나하나를 풀어 준다. 분할 zip 도 한 파일처럼 다룬다.
//!
//! 압축 파일에 적힌 수는 믿지 않는다. 길이와 위치는 모두 실제 크기와 비교한다.

use crate::lang::t;
use crate::crypt::{self, Aes, ZipCrypto};
use crate::names::{nfc, Charset};
use crate::util::{self, long};
use crate::write::{read_at, Record};
use crate::{At, Error, Item, Res};
use flate2::bufread::DeflateDecoder;
use std::fs::File;
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub struct Entry {
    /// 바로잡은 이름(「/」로 나눔, 폴더도 끝에 「/」 없음).
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub packed: u64,
    pub crc: u32,
    /// 실제 압축 방식(AES 로 싸여 있으면 그 안의 것).
    pub method: u16,
    /// AES 세기와 AE 판 번호.
    aes: Option<(u8, u16)>,
    pub encrypted: bool,
    pub modified: Option<SystemTime>,
    pub attr: u32,
    pub symlink: bool,
    /// 조각을 모두 합쳐 보았을 때 앞머리의 위치.
    at: u64,
    pub(crate) record: Record,
}

pub struct Zip {
    pub path: PathBuf,
    pub volumes: Vec<PathBuf>,
    files: Vec<File>,
    /// 조각마다의 시작 위치. 마지막은 전체 길이.
    starts: Vec<u64>,
    pub entries: Vec<Entry>,
    pub comment: Vec<u8>,
}

fn u16_at(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
fn u64_at(b: &[u8], i: usize) -> u64 {
    u32_at(b, i) as u64 | (u32_at(b, i + 4) as u64) << 32
}

fn bad(s: &str) -> Error {
    Error::Bad(s.into())
}

/// `제목.z01` 을 열어도 마지막 조각인 `제목.zip` 을 찾는다.
pub fn main_volume(path: &Path) -> PathBuf {
    let ext = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if ext.len() >= 3 && ext.starts_with('z') && ext[1..].bytes().all(|b| b.is_ascii_digit()) {
        return path.with_extension("zip");
    }
    path.to_path_buf()
}

struct End {
    disk: u32,
    start_disk: u32,
    count: u64,
    size: u64,
    start: u64,
    /// 끝 기록(zip64 면 그것)의 파일 안 위치.
    at: u64,
    comment: Vec<u8>,
}

fn find_end(f: &File, len: u64, path: &Path) -> Res<End> {
    let n = len.min(65557 + 76) as usize;
    let base = len - n as u64;
    let mut b = vec![0; n];
    if read_at(f, &mut b, base).at(path)? != n {
        return Err(bad(t("끝까지 읽지 못했습니다", "Could not read the whole file")));
    }
    let mut i = n.checked_sub(22).ok_or_else(|| bad(t("zip 이 아닙니다", "Not a zip file")))?;
    loop {
        if b[i..].starts_with(b"PK\x05\x06") && i + 22 + u16_at(&b, i + 20) as usize <= n {
            break;
        }
        i = i.checked_sub(1).ok_or_else(|| bad(t("zip 의 끝 목록이 없습니다. 덜 받은 파일일 수 있습니다", "The zip directory is missing. The download may be incomplete")))?;
    }
    let mut e = End {
        disk: u16_at(&b, i + 4) as u32,
        start_disk: u16_at(&b, i + 6) as u32,
        count: u16_at(&b, i + 10) as u64,
        size: u32_at(&b, i + 12) as u64,
        start: u32_at(&b, i + 16) as u64,
        at: base + i as u64,
        comment: b[i + 22..i + 22 + u16_at(&b, i + 20) as usize].to_vec(),
    };
    if i >= 20 && b[i - 20..].starts_with(b"PK\x06\x07") {
        let mut z = [0u8; 56];
        // 앞에 다른 것이 붙은 파일이면 적힌 위치가 틀리므로 바로 앞도 본다.
        for at in [u64_at(&b, i - 12), e.at.saturating_sub(76)] {
            if at < len && read_at(f, &mut z, at).at(path)? == 56 && z.starts_with(b"PK\x06\x06") {
                e.disk = u32_at(&z, 16);
                e.start_disk = u32_at(&z, 20);
                e.count = u64_at(&z, 32);
                e.size = u64_at(&z, 40);
                e.start = u64_at(&z, 48);
                e.at = at;
                break;
            }
        }
    }
    Ok(e)
}

impl Zip {
    pub fn open(path: &Path) -> Res<Zip> {
        let path = main_volume(path);
        let real = long(&path);
        let last = File::open(&real).at(&path)?;
        let last_len = last.metadata().at(&path)?.len();
        let end = find_end(&last, last_len, &path)?;
        if end.disk > 9999 {
            return Err(bad(t("조각 수가 이상합니다", "Invalid number of parts")));
        }
        let (mut volumes, mut files, mut starts) = (Vec::new(), Vec::new(), vec![0u64]);
        for i in 1..=end.disk {
            let mut p = path.with_extension("").into_os_string();
            p.push(format!(".z{i:02}"));
            let p = PathBuf::from(p);
            let f = File::open(long(&p)).map_err(|e| match e.kind() {
                io::ErrorKind::NotFound => Error::MissingVolume(p.clone()),
                _ => Error::Io(p.clone(), e),
            })?;
            let len = f.metadata().at(&p)?.len();
            starts.push(starts[i as usize - 1] + len);
            files.push(f);
            volumes.push(p);
        }
        let last_start = starts[end.disk as usize];
        starts.push(last_start + last_len);
        files.push(last);
        volumes.push(path.clone());

        let mut z = Zip { path, volumes, files, starts, entries: Vec::new(), comment: end.comment };
        let total = last_start + last_len;
        let start_base = *z.starts.get(end.start_disk as usize).ok_or_else(|| bad(t("목록의 조각 번호가 이상합니다", "Invalid part number in the directory")))?;
        let mut start = start_base.saturating_add(end.start);
        // 앞에 실행 파일 같은 것이 붙어 있으면 그만큼 밀린다.
        let mut shift = 0;
        if end.disk == 0 {
            let real_start = end.at.checked_sub(end.size).ok_or_else(|| bad(t("목록의 크기가 이상합니다", "Invalid directory size")))?;
            if real_start > start {
                shift = real_start - start;
                start = real_start;
            }
        }
        if start > total || end.size > total - start {
            return Err(bad(t("목록이 파일 밖을 가리킵니다", "The directory points outside the file")));
        }
        let mut cd = vec![0; end.size as usize];
        z.read_exact_at(&mut cd, start)?;
        z.entries = z.parse(&cd, end.count, shift)?;
        Ok(z)
    }

    fn parse(&self, cd: &[u8], count: u64, shift: u64) -> Res<Vec<Entry>> {
        let mut out = Vec::with_capacity(count.min(cd.len() as u64 / 46) as usize);
        let mut i = 0;
        while i + 46 <= cd.len() && cd[i..].starts_with(b"PK\x01\x02") {
            let h = &cd[i..];
            let (n, x, c) = (u16_at(h, 28) as usize, u16_at(h, 30) as usize, u16_at(h, 32) as usize);
            let end = 46 + n + x + c;
            if h.len() < end {
                return Err(bad(t("목록이 중간에 끊겼습니다", "The directory is cut off")));
            }
            let raw_extra = &h[46 + n..46 + n + x];
            let mut r = Record {
                name: h[46..46 + n].to_vec(),
                made: u16_at(h, 4),
                need: u16_at(h, 6),
                flags: u16_at(h, 8),
                method: u16_at(h, 10),
                dos: u32_at(h, 12),
                crc: u32_at(h, 16),
                packed: u32_at(h, 20) as u64,
                size: u32_at(h, 24) as u64,
                extra: Vec::new(),
                local_extra: Vec::new(),
                comment: h[46 + n + x..end].to_vec(),
                disk: u16_at(h, 34) as u32,
                internal: u16_at(h, 36),
                attr: u32_at(h, 38),
                offset: u32_at(h, 42) as u64,
            };
            let mut aes = None;
            let mut method = r.method;
            let mut modified = None;
            let mut unicode = None;
            let mut e = 0;
            while e + 4 <= raw_extra.len() {
                let (id, len) = (u16_at(raw_extra, e), u16_at(raw_extra, e + 2) as usize);
                let Some(d) = raw_extra.get(e + 4..e + 4 + len) else { break };
                match id {
                    1 => {
                        let mut k = 0;
                        for v in [&mut r.size, &mut r.packed, &mut r.offset] {
                            if *v == 0xFFFF_FFFF && k + 8 <= d.len() {
                                *v = u64_at(d, k);
                                k += 8;
                            }
                        }
                        if r.disk == 0xFFFF && k + 4 <= d.len() {
                            r.disk = u32_at(d, k);
                        }
                    }
                    0x5455 if len >= 5 && d[0] & 1 != 0 => {
                        modified = Some(util::from_unix(u32_at(d, 1) as i32 as i64));
                    }
                    0x7075 if len > 5 && u32_at(d, 1) == crc32fast::hash(&r.name) => {
                        unicode = std::str::from_utf8(&d[5..]).ok().map(str::to_owned);
                    }
                    0x9901 if len >= 7 => {
                        aes = Some((d[4], u16_at(d, 0)));
                        method = u16_at(d, 5);
                    }
                    _ => {}
                }
                if id != 1 {
                    r.extra.extend_from_slice(&raw_extra[e..e + 4 + len]);
                }
                e += 4 + len;
            }
            let base = *self.starts.get(r.disk as usize).ok_or_else(|| bad(t("파일의 조각 번호가 이상합니다", "Invalid part number for a file")))?;
            let unix = r.made >> 8 == 3 || r.made >> 8 == 19;
            out.push(Entry {
                name: unicode.unwrap_or_default(),
                dir: false,
                size: r.size,
                packed: r.packed,
                crc: r.crc,
                method,
                aes: aes.filter(|_| r.method == 99),
                encrypted: r.flags & 1 != 0,
                modified: modified.or_else(|| util::from_dos(r.dos)),
                attr: r.attr & 0x37,
                symlink: unix && r.attr >> 16 & 0o170000 == 0o120000,
                at: base.saturating_add(r.offset).saturating_add(shift),
                record: r,
            });
            i += end;
        }
        if out.len() as u64 != count && !(count == 0xFFFF && out.len() > 0xFFFF) {
            return Err(bad(t("목록의 파일 수가 맞지 않습니다", "The number of files does not match the directory")));
        }
        let unmarked = out.iter().filter(|e| e.record.flags & 0x800 == 0).map(|e| &e.record.name[..]);
        let charset = Charset::detect(unmarked);
        for e in &mut out {
            if e.name.is_empty() {
                let c = if e.record.flags & 0x800 != 0 { Charset::Utf8 } else { charset };
                e.name = c.decode(&e.record.name).into_owned();
            }
            let mut name = nfc(&e.name);
            if name.contains('\\') && !name.contains('/') {
                // 규칙을 어기고 「\」로 나눈 옛 프로그램.
                name = name.replace('\\', "/");
            }
            e.dir = name.ends_with('/') || (e.record.attr & 0x10 != 0 && e.size == 0);
            name.truncate(name.trim_end_matches('/').len());
            e.name = name;
        }
        Ok(out)
    }

    pub fn items(&self) -> Vec<Item> {
        self.entries
            .iter()
            .map(|e| Item {
                name: e.name.clone(),
                dir: e.dir,
                size: e.size,
                packed: e.packed,
                encrypted: e.encrypted,
                modified: e.modified,
            })
            .collect()
    }

    /// 이 엔진이 모르는 압축 방식이 있으면 7-Zip 엔진에 맡겨야 한다.
    pub fn is_simple(&self) -> bool {
        self.entries.iter().all(|e| {
            e.dir || (matches!(e.method, 0 | 8) && e.record.flags & 0x2040 == 0 && (e.record.method != 99 || e.aes.is_some()))
        })
    }

    pub fn is_split(&self) -> bool {
        self.files.len() > 1
    }

    fn read_some_at(&self, buf: &mut [u8], at: u64) -> io::Result<usize> {
        let i = self.starts.partition_point(|&s| s <= at).saturating_sub(1);
        // 길이가 0인 조각이 있어도 읽을 것이 있는 조각을 고른다.
        let Some(f) = self.files.get(i) else { return Ok(0) };
        let room = (self.starts[i + 1] - at).min(buf.len() as u64) as usize;
        read_at(f, &mut buf[..room], at - self.starts[i])
    }

    pub(crate) fn read_exact_at(&self, mut buf: &mut [u8], mut at: u64) -> Res<()> {
        while !buf.is_empty() {
            let n = self.read_some_at(buf, at).at(&self.path)?;
            if n == 0 {
                return Err(bad(t("파일이 중간에 끊겼습니다", "The file is cut off")));
            }
            buf = &mut buf[n..];
            at += n as u64;
        }
        Ok(())
    }

    /// 앞머리를 지나 자료가 시작하는 위치.
    pub(crate) fn data_start(&self, e: &Entry) -> Res<u64> {
        let mut h = [0u8; 30];
        self.read_exact_at(&mut h, e.at)?;
        if !h.starts_with(b"PK\x03\x04") {
            return Err(bad(&crate::tf!("「{}」의 앞머리가 없습니다", "\"{}\" has no header", e.name)));
        }
        let at = e.at + 30 + u16_at(&h, 26) as u64 + u16_at(&h, 28) as u64;
        let total = *self.starts.last().unwrap_or(&0);
        if at > total || e.packed > total - at {
            return Err(bad(&crate::tf!("「{}」이 파일 밖을 가리킵니다", "\"{}\" points outside the file", e.name)));
        }
        Ok(at)
    }

    /// 푼 내용을 읽는 것. 끝까지 읽으면 확인값까지 맞춰 본다.
    pub fn reader<'a>(&'a self, e: &'a Entry, password: Option<&str>) -> Res<Box<dyn Read + 'a>> {
        let start = self.data_start(e)?;
        let raw = |at: u64, left: u64| Raw { zip: self, at, left };
        if !e.encrypted {
            return Ok(unpack(e, raw(start, e.packed), true));
        }
        let password = password.filter(|p| !p.is_empty()).ok_or(Error::NeedPassword)?;
        if let Some((strength, version)) = e.aes {
            if !(1..=3).contains(&strength) {
                return Err(bad(t("알 수 없는 AES 세기", "Unknown AES strength")));
            }
            let salt_len = crypt::salt_len(strength);
            let around = (salt_len + 2 + crypt::MAC_LEN) as u64;
            let len = e.packed.checked_sub(around).ok_or_else(|| bad(t("암호 자료가 너무 짧습니다", "The encrypted data is too short")))?;
            let mut head = [0u8; 18];
            let head = &mut head[..salt_len + 2];
            self.read_exact_at(head, start)?;
            for form in crypt::password_forms(password) {
                let (aes, check) = Aes::new(&form, &head[..salt_len], strength)?;
                if check == head[salt_len..] {
                    let r = AesReader {
                        inner: raw(start + head.len() as u64, len),
                        aes: Some(aes),
                        mac_at: start + head.len() as u64 + len,
                    };
                    // AE-2 는 CRC 를 적지 않는다.
                    return Ok(unpack(e, r, version == 1));
                }
            }
            return Err(Error::WrongPassword);
        }
        let len = e.packed.checked_sub(12).ok_or_else(|| bad(t("암호 자료가 너무 짧습니다", "The encrypted data is too short")))?;
        let mut head = [0u8; 12];
        self.read_exact_at(&mut head, start)?;
        let check = if e.record.flags & 8 != 0 { (e.record.dos >> 8) as u8 } else { (e.crc >> 24) as u8 };
        for form in crypt::password_forms(password) {
            let mut key = ZipCrypto::new(&form);
            let mut h = head;
            key.decrypt(&mut h);
            if h[11] == check {
                return Ok(unpack(e, OldReader { inner: raw(start + 12, len), key }, true));
            }
        }
        Err(Error::WrongPassword)
    }
}

fn unpack<'a>(e: &Entry, r: impl Read + 'a, crc: bool) -> Box<dyn Read + 'a> {
    let (left, want) = (e.size, crc.then_some(e.crc));
    let crc = crc32fast::Hasher::new();
    let buffered = BufReader::with_capacity(128 << 10, r);
    if e.method == 8 {
        Box::new(Check { inner: Inflate(DeflateDecoder::new(buffered)), crc, want, left })
    } else {
        Box::new(Check { inner: buffered, crc, want, left })
    }
}

/// 압축된 내용이 먼저 끝나도 적힌 자리의 끝까지 읽는다. 그래야 암호 확인값을 언제나 살핀다.
struct Inflate<R: io::BufRead>(DeflateDecoder<R>);

impl<R: io::BufRead> Read for Inflate<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        if n == 0 && !buf.is_empty() {
            io::copy(self.0.get_mut(), &mut io::sink())?;
        }
        Ok(n)
    }
}

struct Raw<'a> {
    zip: &'a Zip,
    at: u64,
    left: u64,
}

impl Read for Raw<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.left) as usize;
        if n == 0 {
            return Ok(0);
        }
        let n = self.zip.read_some_at(&mut buf[..n], self.at)?;
        if n == 0 {
            return Err(broken(t("파일이 중간에 끊겼습니다", "The file is cut off")));
        }
        self.at += n as u64;
        self.left -= n as u64;
        Ok(n)
    }
}

pub(crate) fn broken(s: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s.to_string())
}

struct AesReader<'a> {
    inner: Raw<'a>,
    aes: Option<Aes>,
    mac_at: u64,
}

impl Read for AesReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if let Some(aes) = &mut self.aes {
            aes.decrypt(&mut buf[..n]);
        }
        if self.inner.left == 0 {
            if let Some(aes) = self.aes.take() {
                let mut mac = [0; crypt::MAC_LEN];
                self.inner.zip.read_exact_at(&mut mac, self.mac_at).map_err(|_| broken(t("암호 확인값이 없습니다", "The encryption check value is missing")))?;
                if mac != aes.finish() {
                    return Err(broken(t("암호로 잠근 자료가 손상되었습니다", "The encrypted data is damaged")));
                }
            }
        }
        Ok(n)
    }
}

struct OldReader<'a> {
    inner: Raw<'a>,
    key: ZipCrypto,
}

impl Read for OldReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.key.decrypt(&mut buf[..n]);
        Ok(n)
    }
}

/// 푼 크기와 CRC 가 목록에 적힌 것과 같은지 본다. 적힌 것보다 크면 바로 멈춘다(압축 폭탄).
struct Check<R> {
    inner: R,
    crc: crc32fast::Hasher,
    want: Option<u32>,
    left: u64,
}

impl<R: Read> Read for Check<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = self.inner.read(buf)?;
        if n as u64 > self.left {
            return Err(broken(t("적힌 크기보다 큰 내용이 들어 있습니다", "The data is larger than the recorded size")));
        }
        self.left -= n as u64;
        self.crc.update(&buf[..n]);
        if n == 0 {
            if self.left != 0 {
                return Err(broken(t("내용이 중간에 끊겼습니다", "The data is cut off")));
            }
            if self.want.is_some_and(|w| w != self.crc.clone().finalize()) {
                return Err(broken(t("확인값(CRC)이 맞지 않습니다", "The checksum (CRC) does not match")));
            }
        }
        Ok(n)
    }
}
