//! Read only the current session and the input desktop name. Never switch desktops.
#![allow(unsafe_code)]

use super::Session;
use windows_sys::Win32::System::{RemoteDesktop::*, StationsAndDesktops::*};

pub(super) fn current() -> Session {
    let mut buffer = std::ptr::null_mut();
    let mut bytes = 0;
    // SAFETY: WTS supplies the buffer. Check the size and level before accessing
    // the union, and release the allocation on every successful query.
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        ) == 0
            || buffer.is_null()
        {
            return Session::Unknown;
        }
        let state = if bytes as usize >= size_of::<WTSINFOEXW>() {
            let info = buffer.cast::<WTSINFOEXW>().read_unaligned();
            if info.Level == 1 && info.Data.WTSInfoExLevel1.SessionState == WTSActive {
                match info.Data.WTSInfoExLevel1.SessionFlags as u32 {
                    WTS_SESSIONSTATE_LOCK => Session::Locked,
                    WTS_SESSIONSTATE_UNLOCK if default_desktop() => Session::Unlocked,
                    _ => Session::Unknown,
                }
            } else {
                Session::Unknown
            }
        } else {
            Session::Unknown
        };
        WTSFreeMemory(buffer.cast());
        state
    }
}

// A secure prompt or desktop switch can hide the app even during an active session.
fn default_desktop() -> bool {
    let mut name = [0u16; 32];
    let mut bytes = 0;
    // SAFETY: the handle is owned until CloseDesktop and the supplied length is in bytes.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut bytes,
        );
        CloseDesktop(desktop);
        ok != 0 && bytes == 16 && name[..8].iter().copied().eq("Default\0".encode_utf16())
    }
}
