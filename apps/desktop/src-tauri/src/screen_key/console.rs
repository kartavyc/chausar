//! Read the current console login without requesting access to screen contents.
type Ref = *const std::ffi::c_void;

pub(crate) fn unlocked() -> bool {
    use objc2_foundation::NSString;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> Ref;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
        fn CFRelease(value: Ref);
        static kCFBooleanTrue: Ref;
        static kCFBooleanFalse: Ref;
    }
    // SAFETY: The Copy result owns its values until release. NSString is
    // toll-free bridged to CFString and lives through each dictionary lookup.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            return false;
        }
        let get = |key: &str| {
            let key = NSString::from_str(key);
            CFDictionaryGetValue(session, std::ptr::from_ref(&*key).cast())
        };
        let active = active_console(
            // CGSession.h spells the underlying string with two S characters.
            get("kCGSSessionOnConsoleKey"),
            get("kCGSessionLoginDoneKey"),
            get("CGSSessionScreenIsLocked"),
            kCFBooleanTrue,
            kCFBooleanFalse,
        );
        CFRelease(session);
        active
    }
}

// An unlocked console normally omits the lock flag. Unknown values for a
// present key must never count as an unlocked, signed-in console.
fn active_console(console: Ref, logged_in: Ref, locked: Ref, yes: Ref, no: Ref) -> bool {
    console == yes && logged_in == yes && (locked.is_null() || locked == no)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_locked_inactive_and_incomplete_logins() {
        let flags = [0_u8, 1, 2];
        let [no, yes, unknown] = flags.each_ref().map(|v| std::ptr::from_ref(v).cast());
        let missing = std::ptr::null();
        assert!(active_console(yes, yes, missing, yes, no));
        assert!(active_console(yes, yes, no, yes, no));
        for locked in [yes, unknown] {
            assert!(!active_console(yes, yes, locked, yes, no));
        }
        for inactive in [no, missing, unknown] {
            assert!(!active_console(inactive, yes, missing, yes, no));
            assert!(!active_console(yes, inactive, no, yes, no));
        }
    }
}
