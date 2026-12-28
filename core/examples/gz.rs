//! 엔진만 시험하는 명령줄. 배포하지 않는다.
//!   gz c <zip> [-p암호] [-s크기] [-l단계] <파일…>   만들기
//!   gz x <압축> <폴더> [-p암호]                     풀기
//!   gz l <압축> [-p암호]                            목록
//!   gz u <zip> [-p암호] <파일…>                     넣기(같은 이름이면 바꿈)

use dapumzip_core::archive::Archive;
use dapumzip_core::{extract, write, Progress};
use std::path::PathBuf;
use std::time::Instant;

fn main() {
    dapumzip_core::util::full_speed();
    let all: Vec<String> = std::env::args().skip(1).collect();
    let flag = |k: &str| all.iter().find_map(|a| a.strip_prefix(k).map(str::to_owned));
    let rest: Vec<PathBuf> = all.iter().skip(1).filter(|a| !a.starts_with('-')).map(PathBuf::from).collect();
    let password = flag("-p");
    let prog = Progress::default();
    let t = Instant::now();
    let run = || -> dapumzip_core::Res<()> {
        match all.first().map(String::as_str) {
            Some("c") => {
                let mut skipped = Vec::new();
                let inputs = write::collect(&rest[1..], &mut skipped);
                let opt = write::Options {
                    level: flag("-l").and_then(|l| l.parse().ok()).unwrap_or(6),
                    split: flag("-s").and_then(|s| s.parse().ok()),
                    password: password.clone(),
                    overwrite: true,
                    ..Default::default()
                };
                let s = write::create(&rest[0], &inputs, &opt, &prog)?;
                println!("만듦 {}개 · 조각 {} · 빠짐 {:?} {:?}", s.count, s.files.len(), skipped, s.skipped);
            }
            Some("x") => {
                let a = Archive::open(&rest[0], password.as_deref(), &prog)?;
                let mut o = extract::Options::to(&rest[1]);
                o.password = password.clone();
                let r = a.extract(&o, &prog)?;
                println!("풂 {}개 · 문제 {:?}", r.files, r.problems);
            }
            Some("l") => {
                let a = Archive::open(&rest[0], password.as_deref(), &prog)?;
                for i in &a.items {
                    println!("{}{}\t{}{}", i.name, if i.dir { "/" } else { "" }, i.size, if i.encrypted { "\t암호" } else { "" });
                }
            }
            Some("u") => {
                let mut a = Archive::open(&rest[0], password.as_deref(), &prog)?;
                let inputs = write::collect(&rest[1..], &mut Vec::new());
                a.update(&[], &inputs, password.as_deref(), &prog)?;
                println!("고침 · 항목 {}개", a.items.len());
            }
            _ => println!("c·x·l·u"),
        }
        Ok(())
    };
    if let Err(e) = run() {
        println!("오류: {e}");
        std::process::exit(1);
    }
    println!("{:.2}초", t.elapsed().as_secs_f64());
}
