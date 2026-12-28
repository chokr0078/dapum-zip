//! zip 만들기.
//!
//! 파일을 1MB 조각으로 나눠 모든 코어에서 읽고 압축한 다음, 차례대로 한 파일에 적는다.
//! 조각은 앞 조각에 기대지 않으므로 합치면 보통의 deflate 자료가 되고, 어느 프로그램으로나 풀린다.
//! 임시 이름으로 다 쓴 뒤에 제 이름을 붙이므로, 도중에 멈춰도 반쪽 zip 이 남지 않는다.

use crate::lang::t;
use crate::crypt::{self, Aes};
use crate::util::{self, long};
use crate::{names, At, Error, Progress, Res};
use flate2::{Compress, Compression, FlushCompress, Status};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::fs::{self, File};
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

const CHUNK: usize = 1 << 20;
const BUFFER: usize = 4 << 20;
/// 이보다 작게 나누면 이름 목록이 조각에 들어가지 못할 수 있다.
pub const MIN_SPLIT: u64 = 1 << 20;
const BIG: u64 = 0xF000_0000;

pub struct Options {
    /// 1(빠름)~9(작음).
    pub level: u32,
    /// 조각 하나의 크기(바이트).
    pub split: Option<u64>,
    pub password: Option<String>,
    /// 0 이면 모든 코어.
    pub threads: usize,
    pub overwrite: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { level: 6, split: None, password: None, threads: 0, overwrite: false }
    }
}

pub struct Input {
    pub path: PathBuf,
    /// 압축 안의 이름(「/」로 나눔, 폴더도 끝에 「/」 없음).
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: SystemTime,
    pub attr: u32,
}

#[derive(Default, Debug)]
pub struct Summary {
    /// 만들어진 파일. 분할이면 z01 부터, 마지막이 zip.
    pub files: Vec<PathBuf>,
    pub count: usize,
    /// 읽지 못해 빠진 파일과 그 이유.
    pub skipped: Vec<String>,
}

/// 고른 파일과 폴더에서 넣을 것을 모은다. 바로 가기 폴더(링크)는 따라가지 않는다.
pub fn collect(paths: &[PathBuf], skipped: &mut Vec<String>) -> Vec<Input> {
    let mut out = Vec::new();
    let mut tops = HashSet::new();
    for p in paths {
        let base = match p.file_name() {
            Some(n) => names::nfc(&n.to_string_lossy()),
            None => p.to_string_lossy().chars().filter(|c| c.is_alphanumeric()).collect(),
        };
        let mut name = base.clone();
        let mut n = 2;
        while !tops.insert(name.to_lowercase()) {
            name = match base.rfind('.') {
                Some(i) if i > 0 => format!("{} ({n}){}", &base[..i], &base[i..]),
                _ => format!("{base} ({n})"),
            };
            n += 1;
        }
        walk(p, name, &mut out, skipped);
    }
    out
}

fn walk(path: &Path, name: String, out: &mut Vec<Input>, skipped: &mut Vec<String>) {
    let real = long(path);
    let meta = match fs::symlink_metadata(&real) {
        Ok(m) => m,
        Err(e) => return skipped.push(Error::Io(path.into(), e).to_string()),
    };
    if meta.file_type().is_symlink() {
        return skipped.push(crate::tf!("{}: 다른 곳을 가리키는 링크라서 뺐습니다", "{}: skipped, a link to another place", path.display()));
    }
    let dir = meta.is_dir();
    out.push(Input {
        path: real.clone(),
        name: name.clone(),
        dir,
        size: if dir { 0 } else { meta.len() },
        modified: meta.modified().unwrap_or_else(|_| SystemTime::now()),
        attr: meta.file_attributes(),
    });
    if !dir {
        return;
    }
    match fs::read_dir(&real) {
        Ok(rd) => {
            let mut kids: Vec<_> = rd.flatten().map(|e| e.file_name()).collect();
            kids.sort();
            for k in kids {
                let kid = names::nfc(&k.to_string_lossy());
                walk(&path.join(&k), format!("{name}/{kid}"), out, skipped);
            }
        }
        Err(e) => skipped.push(Error::Io(path.into(), e).to_string()),
    }
}

/// 새 zip 을 만든다. `target` 은 `.zip` 으로 끝나는 이름.
pub fn create(target: &Path, inputs: &[Input], opt: &Options, prog: &Progress) -> Res<Summary> {
    if !opt.overwrite && fs::symlink_metadata(long(target)).is_ok() {
        return Err(Error::Exists(target.into()));
    }
    if opt.split.is_some_and(|s| s < MIN_SPLIT) {
        return Err(Error::Unsupported(t("1MB보다 작게 나누기", "splitting into parts smaller than 1MB").into()));
    }
    let own = long(target);
    let inputs: Vec<&Input> = inputs.iter().filter(|i| i.path != own).collect();
    prog.total.store(inputs.iter().map(|i| i.size).sum(), std::sync::atomic::Ordering::Relaxed);
    let before = prog.done.load(std::sync::atomic::Ordering::Relaxed);
    let mut w = Writer::new(target, opt.split)?;
    let mut skipped = w.add(&inputs, opt, prog)?;
    if opt.split.is_some() && w.out.vols.len() == 1 && w.fits_in_one() {
        // 나눌 만큼 크지 않으면 보통 zip 으로 만든다.
        drop(w);
        prog.done.store(before, std::sync::atomic::Ordering::Relaxed);
        w = Writer::new(target, None)?;
        skipped = w.add(&inputs, opt, prog)?;
    }
    let count = w.count as usize;
    let files = w.finish(b"", opt.overwrite)?;
    Ok(Summary { files, count, skipped })
}

/// 압축 안의 파일 하나를 적은 기록 — 앞머리와 끝 목록을 여기서 만든다.
#[derive(Clone, Default)]
pub(crate) struct Record {
    pub name: Vec<u8>,
    pub made: u16,
    pub need: u16,
    pub flags: u16,
    pub method: u16,
    pub dos: u32,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    /// zip64 를 뺀 덧붙임.
    pub extra: Vec<u8>,
    pub local_extra: Vec<u8>,
    pub comment: Vec<u8>,
    pub internal: u16,
    pub attr: u32,
    pub disk: u32,
    pub offset: u64,
}

fn put16(v: &mut Vec<u8>, n: u16) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn put32(v: &mut Vec<u8>, n: u32) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn put64(v: &mut Vec<u8>, n: u64) {
    v.extend_from_slice(&n.to_le_bytes());
}
fn cap32(n: u64) -> u32 {
    n.min(0xFFFF_FFFF) as u32
}

impl Record {
    pub fn local(&self, wide: bool) -> Vec<u8> {
        let mut v = Vec::with_capacity(64 + self.name.len() + self.local_extra.len());
        v.extend_from_slice(b"PK\x03\x04");
        put16(&mut v, if wide { self.need.max(45) } else { self.need });
        put16(&mut v, self.flags);
        put16(&mut v, self.method);
        put32(&mut v, self.dos);
        put32(&mut v, self.crc);
        put32(&mut v, if wide { u32::MAX } else { self.packed as u32 });
        put32(&mut v, if wide { u32::MAX } else { self.size as u32 });
        put16(&mut v, self.name.len() as u16);
        put16(&mut v, (self.local_extra.len() + if wide { 20 } else { 0 }) as u16);
        v.extend_from_slice(&self.name);
        if wide {
            put16(&mut v, 1);
            put16(&mut v, 16);
            put64(&mut v, self.size);
            put64(&mut v, self.packed);
        }
        v.extend_from_slice(&self.local_extra);
        v
    }

    fn central(&self) -> Vec<u8> {
        let mut z = Vec::new();
        for n in [self.size, self.packed, self.offset] {
            if n >= 0xFFFF_FFFF {
                put64(&mut z, n);
            }
        }
        let wide = !z.is_empty();
        let extra = self.extra.len() + if wide { z.len() + 4 } else { 0 };
        let mut v = Vec::with_capacity(46 + self.name.len() + extra + self.comment.len());
        v.extend_from_slice(b"PK\x01\x02");
        put16(&mut v, self.made);
        put16(&mut v, if wide { self.need.max(45) } else { self.need });
        put16(&mut v, self.flags);
        put16(&mut v, self.method);
        put32(&mut v, self.dos);
        put32(&mut v, self.crc);
        put32(&mut v, cap32(self.packed));
        put32(&mut v, cap32(self.size));
        put16(&mut v, self.name.len() as u16);
        put16(&mut v, extra as u16);
        put16(&mut v, self.comment.len() as u16);
        put16(&mut v, self.disk as u16);
        put16(&mut v, self.internal);
        put32(&mut v, self.attr);
        put32(&mut v, cap32(self.offset));
        v.extend_from_slice(&self.name);
        if wide {
            put16(&mut v, 1);
            put16(&mut v, z.len() as u16);
            v.extend_from_slice(&z);
        }
        v.extend_from_slice(&self.extra);
        v.extend_from_slice(&self.comment);
        v
    }
}

struct Vol {
    tmp: PathBuf,
    file: File,
}

/// 조각들로 나뉠 수 있는 출력. 다 쓰지 못하고 사라지면 임시 파일을 치운다.
struct Out {
    target: PathBuf,
    limit: Option<u64>,
    vols: Vec<Vol>,
    /// 지금 조각에서의 위치(버퍼에 있는 것까지).
    pos: u64,
    buf: Vec<u8>,
}

impl Out {
    fn new(target: &Path, limit: Option<u64>) -> Res<Out> {
        let mut o = Out {
            target: long(target),
            limit,
            vols: Vec::new(),
            pos: 0,
            buf: Vec::with_capacity(BUFFER + CHUNK),
        };
        o.open_next()?;
        if limit.is_some() {
            o.write(b"PK\x07\x08")?;
        }
        Ok(o)
    }

    fn open_next(&mut self) -> Res<()> {
        self.flush()?;
        if self.vols.len() >= 9999 {
            return Err(Error::Unsupported(t("조각이 너무 많습니다. 더 크게 나누세요", "Too many parts. Use a larger part size").into()));
        }
        let name = self.target.file_name().unwrap_or_default().to_string_lossy();
        let tmp = self.target.with_file_name(format!(
            "~{name}.{}-{}.dapumzip-tmp",
            std::process::id(),
            self.vols.len() + 1
        ));
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(1)
            .open(&tmp)
            .at(&tmp)?;
        self.vols.push(Vol { tmp, file });
        self.pos = 0;
        Ok(())
    }

    fn disk(&self) -> u32 {
        self.vols.len() as u32 - 1
    }

    /// 앞머리처럼 두 조각에 걸치면 안 되는 것을 쓰기 전에 부른다.
    fn reserve(&mut self, len: usize) -> Res<()> {
        if let Some(limit) = self.limit {
            if self.pos + len as u64 > limit {
                self.open_next()?;
            }
        }
        Ok(())
    }

    fn write(&mut self, mut data: &[u8]) -> Res<()> {
        while !data.is_empty() {
            let mut n = data.len();
            if let Some(limit) = self.limit {
                if self.pos >= limit {
                    self.open_next()?;
                }
                n = n.min((limit - self.pos) as usize);
            }
            let (now, rest) = data.split_at(n);
            self.buf.extend_from_slice(now);
            self.pos += n as u64;
            if self.buf.len() >= BUFFER {
                self.flush()?;
            }
            data = rest;
        }
        Ok(())
    }

    fn flush(&mut self) -> Res<()> {
        if let Some(v) = self.vols.last() {
            let at = self.pos - self.buf.len() as u64;
            write_at(&v.file, &self.buf, at).at(&v.tmp)?;
            self.buf.clear();
        }
        Ok(())
    }

    fn patch(&mut self, disk: u32, at: u64, data: &[u8]) -> Res<()> {
        self.flush()?;
        let v = &self.vols[disk as usize];
        write_at(&v.file, data, at).at(&v.tmp)
    }

    fn close(mut self, overwrite: bool) -> Res<Vec<PathBuf>> {
        self.flush()?;
        let last = self.vols.len() - 1;
        let stem = self.target.with_extension("");
        let mut done = Vec::new();
        for (i, v) in self.vols.iter().enumerate() {
            let to = if i == last {
                self.target.clone()
            } else {
                let mut s = stem.clone().into_os_string();
                s.push(format!(".z{:02}", i + 1));
                PathBuf::from(s)
            };
            if !overwrite && fs::symlink_metadata(&to).is_ok() {
                return Err(Error::Exists(to));
            }
            v.file.sync_data().at(&v.tmp)?;
            done.push(to);
        }
        let vols: Vec<PathBuf> = self.vols.drain(..).map(|v| v.tmp).collect();
        // 조각이 여럿이면 하나씩 바뀌므로, 옛것을 옆에 두었다가 모두 바뀐 뒤에 지운다.
        let mut old: Vec<(PathBuf, PathBuf)> = Vec::new();
        for (i, (tmp, to)) in vols.iter().zip(&done).enumerate() {
            let r = if last > 0 && fs::symlink_metadata(to).is_ok() {
                let aside = with_end(tmp, ".old");
                fs::rename(to, &aside).map(|_| old.push((aside, to.clone())))
            } else {
                Ok(())
            };
            if let Err(e) = r.and_then(|_| fs::rename(tmp, to)) {
                for left in vols[i..].iter().chain(&done[..i]) {
                    let _ = fs::remove_file(left);
                }
                for (aside, to) in &old {
                    let _ = fs::rename(aside, to);
                }
                return Err(Error::Io(to.clone(), e));
            }
        }
        for (aside, _) in &old {
            let _ = fs::remove_file(aside);
        }
        Ok(done)
    }
}

fn with_end(p: &Path, end: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(end);
    s.into()
}

impl Drop for Out {
    fn drop(&mut self) {
        for v in self.vols.drain(..) {
            drop(v.file);
            let _ = fs::remove_file(&v.tmp);
        }
    }
}

fn write_at(f: &File, mut data: &[u8], mut at: u64) -> std::io::Result<()> {
    while !data.is_empty() {
        let n = f.seek_write(data, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        data = &data[n..];
        at += n as u64;
    }
    Ok(())
}

/// 채울 수 있는 만큼 읽고 읽은 길이를 돌려준다.
pub(crate) fn read_at(f: &File, buf: &mut [u8], mut at: u64) -> std::io::Result<usize> {
    let mut got = 0;
    while got < buf.len() {
        match f.seek_read(&mut buf[got..], at) {
            Ok(0) => break,
            Ok(n) => {
                got += n;
                at += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(got)
}

type Task = Box<dyn FnOnce() + Send>;

struct Pool {
    tx: Option<Sender<Task>>,
    threads: Vec<JoinHandle<()>>,
}

impl Pool {
    fn new(n: usize) -> Pool {
        let (tx, rx) = channel::<Task>();
        let rx = Arc::new(Mutex::new(rx));
        let threads = (0..n)
            .map(|_| {
                let rx = Arc::clone(&rx);
                std::thread::spawn(move || loop {
                    let task = match rx.lock() {
                        Ok(r) => r.recv(),
                        Err(_) => break,
                    };
                    match task {
                        Ok(t) => t(),
                        Err(_) => break,
                    }
                })
            })
            .collect();
        Pool { tx: Some(tx), threads }
    }

    fn run<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
        let (tx, rx) = sync_channel(1);
        if let Some(q) = &self.tx {
            let _ = q.send(Box::new(move || {
                let _ = tx.send(f());
            }));
        }
        rx
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.tx = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

pub fn thread_count(n: usize) -> usize {
    if n > 0 {
        n
    } else {
        std::thread::available_parallelism().map_or(4, |n| n.get())
    }
}

thread_local! {
    static PACKER: RefCell<Option<(u32, Compress)>> = const { RefCell::new(None) };
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn deflate(level: u32, input: &[u8], last: bool) -> Res<Vec<u8>> {
    PACKER.with(|cell| {
        let mut cell = cell.borrow_mut();
        if cell.as_ref().is_none_or(|(l, _)| *l != level) {
            *cell = Some((level, Compress::new(Compression::new(level), false)));
        }
        let c = &mut cell.as_mut().expect("방금 넣음").1;
        c.reset();
        let mut out = Vec::with_capacity(input.len() + input.len() / 1000 + 128);
        let how = if last { FlushCompress::Finish } else { FlushCompress::Full };
        loop {
            let used = c.total_in() as usize;
            let st = c
                .compress_vec(&input[used..], &mut out, how)
                .map_err(|e| Error::Bad(crate::tf!("압축 오류: {e}", "Compression error: {e}")))?;
            let done = if last {
                st == Status::StreamEnd
            } else {
                c.total_in() as usize == input.len() && out.len() < out.capacity()
            };
            if done {
                return Ok(out);
            }
            out.reserve(out.capacity() / 4 + 1024);
        }
    })
}

/// 이미 압축된 형식은 다시 압축해도 줄지 않는다.
fn is_packed(name: &str) -> bool {
    const EXT: &str = " zip 7z rar gz bz2 xz zst lz4 br egg alz cab jar apk epub hwpx docx xlsx pptx \
        jpg jpeg png gif webp avif heic mp3 m4a aac ogg opus flac mp4 m4v mkv webm mov avi wmv \
        safetensors gguf woff2 ";
    name.rsplit_once('.')
        .is_some_and(|(_, e)| EXT.contains(&format!(" {} ", e.to_ascii_lowercase())))
}

/// 앞·가운데·끝을 조금씩 압축해 보고 줄어드는지 본다.
fn shrinks(f: &File, size: u64) -> bool {
    const N: usize = 64 << 10;
    let mut buf = vec![0; N];
    let (mut raw, mut packed) = (0, 0);
    for at in [0, size / 2, size.saturating_sub(N as u64)] {
        let Ok(n) = read_at(f, &mut buf, at) else { return true };
        let Ok(d) = deflate(1, &buf[..n], true) else { return true };
        raw += n;
        packed += d.len();
    }
    packed * 100 < raw * 97
}

struct Packed {
    crc: u32,
    raw: u64,
    stored: bool,
    data: Vec<u8>,
    seal: Option<Seal>,
}

/// AES 로 잠근 파일의 앞뒤에 붙는 것.
struct Seal {
    salt: [u8; 16],
    check: [u8; 2],
    mac: [u8; crypt::MAC_LEN],
}

impl Packed {
    fn seal(mut self, password: Option<&[u8]>) -> Res<Packed> {
        if let Some(pw) = password {
            let salt = crypt::random_salt()?;
            let (mut a, check) = Aes::new(pw, &salt, 3)?;
            a.encrypt(&mut self.data);
            self.seal = Some(Seal { salt, check, mac: a.finish() });
        }
        Ok(self)
    }
}

fn read_part(f: &File, at: u64, len: usize, use_it: impl FnOnce(&[u8]) -> Res<Packed>, path: &Path) -> Res<Packed> {
    INPUT.with(|cell| {
        let mut buf = cell.borrow_mut();
        if buf.len() < len {
            buf.resize(len, 0);
        }
        let n = read_at(f, &mut buf[..len], at).at(path)?;
        use_it(&buf[..n])
    })
}

enum Step {
    Dir(usize),
    Whole(usize, Receiver<Res<Packed>>),
    Begin(usize, bool),
    Part(Receiver<Res<Packed>>, bool),
    Skip(String),
}

struct Large {
    index: usize,
    file: Arc<File>,
    at: u64,
    store: bool,
}

/// 지금 적고 있는 큰 파일.
struct Open {
    record: Record,
    wide: bool,
    crc: crc32fast::Hasher,
    aes: Option<Aes>,
}

pub(crate) struct Writer {
    out: Out,
    central: Vec<Vec<u8>>,
    count: u64,
}

impl Writer {
    pub fn new(target: &Path, split: Option<u64>) -> Res<Writer> {
        Ok(Writer { out: Out::new(target, split)?, central: Vec::new(), count: 0 })
    }

    fn fits_in_one(&self) -> bool {
        let tail: usize = self.central.iter().map(Vec::len).sum::<usize>() + 98;
        self.out.limit.is_none_or(|l| self.out.pos + tail as u64 <= l)
    }

    /// 파일들을 넣고, 읽지 못해 빠진 것을 알려 준다.
    pub fn add(&mut self, inputs: &[&Input], opt: &Options, prog: &Progress) -> Res<Vec<String>> {
        let n = thread_count(opt.threads);
        let pool = Pool::new(n);
        let password = opt.password.as_ref().filter(|p| !p.is_empty()).map(|p| p.as_bytes());
        let level = opt.level.clamp(1, 9);
        let mut skipped = Vec::new();
        let mut queue: VecDeque<Step> = VecDeque::new();
        let mut next = 0;
        let mut large: Option<Large> = None;
        let mut open: Option<Open> = None;
        loop {
            while queue.len() < n * 4 {
                if let Some(l) = &mut large {
                    let size = inputs[l.index].size;
                    let len = (size - l.at).min(CHUNK as u64) as usize;
                    let last = l.at + len as u64 == size;
                    let (file, at, store) = (Arc::clone(&l.file), l.at, l.store);
                    let path = inputs[l.index].path.clone();
                    let rx = pool.run(move || {
                        read_part(&file, at, len, |raw| {
                            if raw.len() != len {
                                return Err(Error::Bad(crate::tf!("{}: 읽는 동안 파일이 바뀌었습니다", "{}: the file changed while it was being read", path.display())));
                            }
                            let data = if store { raw.to_vec() } else { deflate(level, raw, last)? };
                            Ok(Packed { crc: crc32fast::hash(raw), raw: len as u64, stored: store, data, seal: None })
                        }, &path)
                    });
                    queue.push_back(Step::Part(rx, last));
                    l.at += len as u64;
                    if last {
                        large = None;
                    }
                    continue;
                }
                let Some(input) = inputs.get(next) else { break };
                let index = next;
                next += 1;
                if input.dir {
                    queue.push_back(Step::Dir(index));
                } else if input.size <= CHUNK as u64 {
                    let (path, len) = (input.path.clone(), input.size as usize);
                    let store = is_packed(&input.name);
                    let pw = password.map(<[u8]>::to_vec);
                    let rx = pool.run(move || {
                        let f = File::open(&path).at(&path)?;
                        // 그사이 커졌는지 보려고 한 바이트 더 읽는다.
                        read_part(&f, 0, len + 1, |raw| {
                            if raw.len() > len {
                                return Err(Error::Bad(crate::tf!("{}: 읽는 동안 파일이 바뀌었습니다", "{}: the file changed while it was being read", path.display())));
                            }
                            let crc = crc32fast::hash(raw);
                            let size = raw.len() as u64;
                            if !store {
                                let data = deflate(level, raw, true)?;
                                if data.len() < raw.len() {
                                    return Packed { crc, raw: size, stored: false, data, seal: None }.seal(pw.as_deref());
                                }
                            }
                            Packed { crc, raw: size, stored: true, data: raw.to_vec(), seal: None }.seal(pw.as_deref())
                        }, &path)
                    });
                    queue.push_back(Step::Whole(index, rx));
                } else {
                    match File::open(&input.path) {
                        Ok(f) => {
                            let store = is_packed(&input.name) || !shrinks(&f, input.size);
                            queue.push_back(Step::Begin(index, store));
                            large = Some(Large { index, file: Arc::new(f), at: 0, store });
                        }
                        Err(e) => {
                            prog.add(input.size);
                            queue.push_back(Step::Skip(Error::Io(input.path.clone(), e).to_string()));
                        }
                    }
                }
            }
            prog.check()?;
            let Some(step) = queue.pop_front() else { break };
            let lost = || Error::Bad(t("작업 스레드가 멈췄습니다", "A worker thread stopped").into());
            match step {
                Step::Skip(why) => skipped.push(why),
                Step::Dir(i) => {
                    let mut r = record(inputs[i], 0, None);
                    self.begin(&mut r, false)?;
                    self.end(r);
                }
                Step::Whole(i, rx) => match rx.recv().map_err(|_| lost())? {
                    Ok(p) => {
                        prog.set_name(&inputs[i].name);
                        self.whole(inputs[i], p, password)?;
                        prog.add(inputs[i].size);
                    }
                    Err(e) => {
                        prog.add(inputs[i].size);
                        skipped.push(e.to_string());
                    }
                },
                Step::Begin(i, store) => {
                    prog.set_name(&inputs[i].name);
                    let mut r = record(inputs[i], if store { 0 } else { 8 }, password);
                    let wide = inputs[i].size >= BIG;
                    self.begin(&mut r, wide)?;
                    let mut aes = None;
                    if let Some(pw) = password {
                        let salt = crypt::random_salt()?;
                        let (a, check) = Aes::new(pw, &salt, 3)?;
                        self.out.write(&salt)?;
                        self.out.write(&check)?;
                        r.packed = 18;
                        aes = Some(a);
                    }
                    open = Some(Open { record: r, wide, crc: crc32fast::Hasher::new(), aes });
                }
                Step::Part(rx, last) => {
                    let mut p = rx.recv().map_err(|_| lost())??;
                    debug_assert!(p.stored || !p.data.is_empty());
                    let o = open.as_mut().ok_or_else(lost)?;
                    if let Some(a) = &mut o.aes {
                        a.encrypt(&mut p.data);
                    }
                    self.out.write(&p.data)?;
                    o.record.packed += p.data.len() as u64;
                    o.record.size += p.raw;
                    o.crc.combine(&crc32fast::Hasher::new_with_initial_len(p.crc, p.raw));
                    prog.add(p.raw);
                    if last {
                        let mut o = open.take().ok_or_else(lost)?;
                        match o.aes {
                            Some(a) => {
                                self.out.write(&a.finish())?;
                                o.record.packed += crypt::MAC_LEN as u64;
                            }
                            None => o.record.crc = o.crc.finalize(),
                        }
                        let head = o.record.local(o.wide);
                        self.out.patch(o.record.disk, o.record.offset, &head)?;
                        self.end(o.record);
                    }
                }
            }
        }
        Ok(skipped)
    }

    fn whole(&mut self, input: &Input, p: Packed, password: Option<&[u8]>) -> Res<()> {
        let mut r = record(input, if p.stored { 0 } else { 8 }, password);
        r.size = p.raw;
        r.crc = p.crc;
        r.packed = p.data.len() as u64;
        if p.seal.is_some() {
            r.packed += 18 + crypt::MAC_LEN as u64;
            r.crc = 0;
        }
        self.begin(&mut r, false)?;
        if let Some(seal) = &p.seal {
            self.out.write(&seal.salt)?;
            self.out.write(&seal.check)?;
        }
        self.out.write(&p.data)?;
        if let Some(seal) = &p.seal {
            self.out.write(&seal.mac)?;
        }
        self.end(r);
        Ok(())
    }

    /// 앞머리를 적고 그 위치를 기록에 넣는다.
    pub fn begin(&mut self, r: &mut Record, wide: bool) -> Res<()> {
        let head = r.local(wide);
        self.out.reserve(head.len())?;
        r.disk = self.out.disk();
        r.offset = self.out.pos;
        self.out.write(&head)
    }

    pub fn raw(&mut self, data: &[u8]) -> Res<()> {
        self.out.write(data)
    }

    pub fn end(&mut self, r: Record) {
        self.central.push(r.central());
        self.count += 1;
    }

    pub fn finish(mut self, comment: &[u8], overwrite: bool) -> Res<Vec<PathBuf>> {
        self.tail(comment)?;
        self.out.close(overwrite)
    }

    /// 끝 목록까지 쓰되 제 이름은 붙이지 않는다. 확인한 뒤 옛 파일과 바꾸려고 쓴다.
    pub fn finish_unnamed(mut self, comment: &[u8]) -> Res<PathBuf> {
        self.tail(comment)?;
        self.out.flush()?;
        let v = self.out.vols.pop().ok_or_else(|| Error::Bad(t("쓴 것이 없습니다", "Nothing was written").into()))?;
        let done = v.file.sync_data().at(&v.tmp);
        drop(v.file);
        if let Err(e) = done {
            let _ = fs::remove_file(&v.tmp);
            return Err(e);
        }
        Ok(v.tmp)
    }

    fn tail(&mut self, comment: &[u8]) -> Res<()> {
        let central = std::mem::take(&mut self.central);
        if let Some(first) = central.first() {
            self.out.reserve(first.len())?;
        }
        let (start_disk, start) = (self.out.disk(), self.out.pos);
        let mut here = 0u64;
        let mut size = 0u64;
        for c in &central {
            let disk = self.out.disk();
            self.out.reserve(c.len())?;
            if self.out.disk() != disk {
                here = 0;
            }
            self.out.write(c)?;
            here += 1;
            size += c.len() as u64;
        }
        let disk = self.out.disk();
        self.out.reserve(98 + comment.len())?;
        if self.out.disk() != disk {
            here = 0;
        }
        let disk = self.out.disk();
        let mut v = Vec::new();
        if self.count >= 0xFFFF || size >= 0xFFFF_FFFF || start >= 0xFFFF_FFFF {
            let at = self.out.pos;
            v.extend_from_slice(b"PK\x06\x06");
            put64(&mut v, 44);
            put16(&mut v, 45);
            put16(&mut v, 45);
            put32(&mut v, disk);
            put32(&mut v, start_disk);
            put64(&mut v, here);
            put64(&mut v, self.count);
            put64(&mut v, size);
            put64(&mut v, start);
            v.extend_from_slice(b"PK\x06\x07");
            put32(&mut v, disk);
            put64(&mut v, at);
            put32(&mut v, disk + 1);
        }
        v.extend_from_slice(b"PK\x05\x06");
        put16(&mut v, disk as u16);
        put16(&mut v, start_disk as u16);
        put16(&mut v, here.min(0xFFFF) as u16);
        put16(&mut v, self.count.min(0xFFFF) as u16);
        put32(&mut v, cap32(size));
        put32(&mut v, cap32(start));
        put16(&mut v, comment.len() as u16);
        v.extend_from_slice(comment);
        self.out.write(&v)
    }
}

fn record(i: &Input, method: u16, password: Option<&[u8]>) -> Record {
    let mut name = i.name.clone();
    if i.dir {
        name.push('/');
    }
    let secs = i
        .modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut extra = Vec::new();
    if let Ok(s) = i32::try_from(secs) {
        extra.extend_from_slice(&[0x55, 0x54, 5, 0, 1]);
        extra.extend_from_slice(&s.to_le_bytes());
    }
    let mut r = Record {
        flags: if name.is_ascii() { 0 } else { 0x800 },
        name: name.into_bytes(),
        made: 45,
        need: 20,
        method,
        dos: util::to_dos(i.modified),
        // 읽기 전용·숨김·시스템·폴더·보관만 남긴다.
        attr: i.attr & 0x37,
        ..Default::default()
    };
    if password.is_some() && !i.dir {
        r.flags |= 1;
        r.need = 51;
        r.method = 99;
        extra.extend_from_slice(&[0x01, 0x99, 7, 0, 2, 0, b'A', b'E', 3]);
        extra.extend_from_slice(&method.to_le_bytes());
    }
    r.local_extra = extra.clone();
    r.extra = extra;
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read::Zip;
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;

    fn noise(n: usize, mut x: u32) -> Vec<u8> {
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    fn make(dir: &Path, seed: u32, split: Option<u64>, password: Option<&str>) -> Res<Summary> {
        let (a, b) = (dir.join("가.txt"), dir.join("나.bin"));
        fs::write(&a, "가나다라 ".repeat(2000)).unwrap();
        fs::write(&b, noise(3_000_000, seed)).unwrap();
        let opt = Options { level: 6, split, password: password.map(Into::into), threads: 0, overwrite: true };
        create(&dir.join("묶음.zip"), &collect(&[a, b], &mut Vec::new()), &opt, &Progress::default())
    }

    fn all(dir: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<_> = fs::read_dir(dir).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("묶음"))
            .map(|e| (e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).unwrap())).collect();
        v.sort();
        v
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dapumzip-{name}-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn clear(d: &Path) {
        for e in fs::read_dir(d).unwrap().flatten() {
            fs::remove_file(e.path()).unwrap();
        }
        fs::remove_dir(d).unwrap();
    }

    #[test]
    fn split_is_replaced_whole_or_not_at_all() {
        let d = folder("split");
        make(&d, 7, Some(MIN_SPLIT), None).unwrap();
        let old = all(&d);
        assert!(old.len() >= 3, "{}", old.len());
        // 마지막 조각을 다른 프로그램이 쥐고 있으면 앞 조각도 옛것이 남아야 한다.
        let hold = File::options().read(true).share_mode(1).open(d.join("묶음.zip")).unwrap();
        assert!(make(&d, 9, Some(MIN_SPLIT), None).is_err());
        assert!(all(&d) == old);
        drop(hold);
        make(&d, 9, Some(MIN_SPLIT), None).unwrap();
        let new = all(&d);
        assert!(new.len() == old.len() && new != old);
        clear(&d);
    }

    #[test]
    fn locked_file_with_added_bytes_is_refused() {
        let d = folder("mac");
        make(&d, 7, None, Some("비밀")).unwrap();
        let mut zip = Zip::open(&d.join("묶음.zip")).unwrap();
        let i = zip.entries.iter().position(|e| e.size < 100_000).unwrap();
        let mut out = Vec::new();
        zip.reader(&zip.entries[i], Some("비밀")).unwrap().read_to_end(&mut out).unwrap();
        // 압축된 내용은 멀쩡한데 뒤에 다른 바이트가 붙은 것처럼 꾸민다.
        zip.entries[i].packed += 300_000;
        assert!(zip.reader(&zip.entries[i], Some("비밀")).unwrap().read_to_end(&mut Vec::new()).is_err());
        drop(zip);
        clear(&d);
    }
}
