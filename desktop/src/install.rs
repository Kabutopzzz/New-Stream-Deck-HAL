//! Putting the program where Windows looks for it, and the few direct Windows calls.

use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::{env, fs};

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONERROR, MB_OK, SW_RESTORE,
};

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn complain(text: &str) {
    let (text, title) = (wide(text), wide("Mark Deck"));
    // SAFETY: both strings end in NUL and outlive the call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

/// Holds the claim to be the only copy running; `None` after bringing the running one forward.
pub fn only_one() -> Option<HANDLE> {
    let name = env::var("MARKDECK_DATA").map_or_else(
        |_| "MarkDeckDesktop".to_owned(),
        |_| format!("MarkDeckDesktop{}", std::process::id()),
    );
    let (name, title) = (wide(&name), wide("Mark Deck"));
    // SAFETY: the strings end in NUL and outlive the calls; a null window is checked for.
    unsafe {
        let mutex = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(mutex);
        }
        let window = FindWindowW(std::ptr::null(), title.as_ptr());
        if !window.is_null() {
            ShowWindow(window, SW_RESTORE);
            SetForegroundWindow(window);
        }
    }
    None
}

/// Copies the program to the player's own programs and puts it on the desktop and in Start.
pub fn install() {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let result = (|| -> std::io::Result<PathBuf> {
        let base = env::var_os("LOCALAPPDATA").ok_or(std::io::ErrorKind::NotFound)?;
        let folder = PathBuf::from(base).join("Programs").join("Mark Deck");
        fs::create_dir_all(&folder)?;
        let program = folder.join("Mark Deck.exe");
        fs::copy(env::current_exe()?, &program)?;
        // The path goes in as a variable, never as part of the script.
        let script = "$s = New-Object -ComObject WScript.Shell; \
            foreach ($d in 'Desktop','Programs') { \
            $l = $s.CreateShortcut((Join-Path ([Environment]::GetFolderPath($d)) 'Mark Deck.lnk')); \
            $l.TargetPath = $env:MARKDECK_EXE; $l.Description = 'Star Citizen live deck (unofficial)'; \
            $l.Save() }";
        let done = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("MARKDECK_EXE", &program)
            .creation_flags(CREATE_NO_WINDOW)
            .status()?;
        if !done.success() {
            return Err(std::io::Error::other("the shortcuts could not be made"));
        }
        Ok(program)
    })();
    match result {
        Ok(program) => {
            let _ = Command::new(program).spawn();
        }
        Err(error) => complain(&format!("Mark Deck could not be installed: {error}\n\nIf it is open, close it and try again.")),
    }
}
