//! 다품집 — 광고 없는 압축 프로그램.
//!
//!   DapumZip.exe                      창 열기
//!   DapumZip.exe 묶음.zip              압축 안 보기
//!   DapumZip.exe /here|/folder 압축…    여기에 풀기 · 폴더로 풀기
//!   DapumZip.exe /zip|/options 파일…    zip으로 압축 · 나눠서·암호로 압축
#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]

mod about;
mod menu;
mod ops;
mod ui;
mod update;
mod watch;
mod window;

use dapumzip_core::{lang, tf};
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    update::after(&mut args);
    lang::set(&window::load_language());
    let verb = match args.first() {
        Some(a) if ["/here", "/folder", "/zip", "/options"].contains(&a.as_str()) => args.remove(0),
        _ => {
            window::run(args.iter().map(|a| menu::absolute(a)).collect());
            return ExitCode::SUCCESS;
        }
    };
    let files: Vec<PathBuf> = args.iter().map(|a| menu::absolute(a)).collect();
    if files.is_empty() {
        return ExitCode::FAILURE;
    }
    let Some(files) = menu::gather(&verb, files) else { return ExitCode::SUCCESS };
    ui::init();
    let owner = std::ptr::null_mut();
    let ok = match verb.as_str() {
        "/here" | "/folder" => files.iter().fold(true, |ok, f| ops::extract_here(f, verb == "/folder") && ok),
        _ => ops::create(owner, &files, verb == "/zip").is_some(),
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
