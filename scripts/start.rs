#![windows_subsystem = "windows"]

use std::{ffi::OsStr, os::windows::ffi::OsStrExt, process::Command, ptr};

#[link(name = "user32")]
unsafe extern "system" {
    fn MessageBoxW(window: usize, message: *const u16, title: *const u16, style: u32) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn FreeLibrary(module: usize) -> i32;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        args: *const u16,
        dir: *const u16,
        show: i32,
    ) -> isize;
}
fn wide(value: &str) -> Vec<u16> {
    OsStr::new(value).encode_wide().chain(Some(0)).collect()
}
fn dialog(message: &str, style: u32) -> i32 {
    unsafe { MessageBoxW(0, wide(message).as_ptr(), wide("Aibro").as_ptr(), style) }
}
fn launch() -> std::io::Result<()> {
    // Look in the application directory and System32, as on a normal portable install.
    let runtime = unsafe { LoadLibraryExW(wide("VCRUNTIME140.dll").as_ptr(), 0, 0x200 | 0x800) };
    if runtime == 0 {
        if dialog(
            "Aibro 실행에 필요한 Microsoft Visual C++ x64 런타임을 불러올 수 없습니다. 공식 다운로드 페이지를 열까요? 설치 또는 복구 후 Aibro-Start.exe를 다시 실행하세요.",
            0x34,
        ) == 6
        {
            let url = wide("https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist");
            if unsafe { ShellExecuteW(0, ptr::null(), url.as_ptr(), ptr::null(), ptr::null(), 1) }
                <= 32
            {
                dialog(
                    "다운로드 페이지를 열 수 없습니다. README.md의 Microsoft 설치 링크를 이용하세요.",
                    0x10,
                );
            }
        }
        return Ok(());
    }
    unsafe { FreeLibrary(runtime) };
    Command::new(std::env::current_exe()?.with_file_name("aibro.exe"))
        .args(std::env::args_os().skip(1))
        .spawn()?;
    Ok(())
}
fn main() {
    if let Err(error) = launch() {
        dialog(&format!("Aibro를 시작할 수 없습니다.\n{error}"), 0x10);
        std::process::exit(1);
    }
}
