//! The installed Windows PowerShell hosts a fixed, local Forms picker. No
//! script, coordinates or paths are accepted from the renderer.
use super::{MAX_BYTES, Region, run};
use std::ffi::{OsString, c_void};
use std::os::windows::{ffi::OsStringExt, process::CommandExt};
use std::path::PathBuf;
use std::process::Command;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}
#[link(name = "wtsapi32")]
unsafe extern "system" {
    fn WTSQuerySessionInformationW(
        server: *mut c_void,
        session: u32,
        class: u32,
        buffer: *mut *mut c_void,
        bytes: *mut u32,
    ) -> i32;
    fn WTSFreeMemory(buffer: *mut c_void);
}

fn powershell() -> Option<PathBuf> {
    let mut dir = [0; 512];
    // SAFETY: The length is in UTF-16 code units, including room for the terminator.
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&dir[..n])).join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

pub fn available() -> bool {
    powershell().is_some_and(|p| p.is_file())
}

// WTSINFOEXW starts with a DWORD level and an eight-byte aligned union.
// Level one begins with SessionId, SessionState and SessionFlags.
pub fn unlocked() -> bool {
    const SESSION_INFO_EX: u32 = 25;
    let mut data = std::ptr::null_mut();
    let mut size = 0;
    // SAFETY: WTS owns this allocation until WTSFreeMemory. Inspect only the
    // checked prefix. Unknown, locked and disconnected sessions fail closed.
    unsafe {
        if WTSQuerySessionInformationW(std::ptr::null_mut(), u32::MAX, SESSION_INFO_EX, &mut data, &mut size)
            == 0
            || data.is_null()
        {
            return false;
        }
        let active = size >= 20 && {
            // The DWORD after Level is alignment padding, never read it.
            let words = data.cast::<u32>();
            words.read_unaligned() == 1
                && words.add(3).read_unaligned() == 0
                && words.add(4).read_unaligned() == 1
        };
        WTSFreeMemory(data);
        active
    }
}

pub fn pick(monitors: &[Region]) -> Result<Option<(Region, Vec<u8>)>, ()> {
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let (status, data) = run(
        Command::new(powershell().ok_or(())?).creation_flags(CREATE_NO_WINDOW).args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-STA",
            "-Command",
            include_str!("pick.ps1"),
        ]),
        MAX_BYTES + 16,
        70,
    )?;
    if status != Some(0) {
        return Err(());
    }
    if data.is_empty() {
        return Ok(None);
    }
    let (area, png) = Region::windows_selection(&data).ok_or(())?;
    area.inside(monitors).then(|| Some((area, png.to_vec()))).ok_or(())
}
