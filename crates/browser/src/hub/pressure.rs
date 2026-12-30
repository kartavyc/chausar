//! A fresh reading for each relevant sweep. Free pages on macOS do not
//! describe system pressure, especially with file caching and compression.
#[cfg(target_os = "macos")]
pub(super) fn is_high() -> bool {
    elevated(mac_level())
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn elevated(level: Option<i32>) -> bool {
    // Darwin MEMORYSTATUS pressure flags: normal 1, warning 2, critical 4.
    // An unavailable or unrecognised reading keeps the normal delay.
    matches!(level, Some(2 | 4))
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn mac_level() -> Option<i32> {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            old: *mut c_void,
            size: *mut usize,
            new: *mut c_void,
            new_size: usize,
        ) -> c_int;
    }

    let mut level: c_int = 0;
    let mut size = size_of::<c_int>();
    // SAFETY: the name is NUL-terminated, the writable buffer has exactly
    // the supplied size, and a null new value makes this a read-only query.
    let result = unsafe {
        sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (result == 0 && size == size_of::<c_int>()).then_some(level)
}

#[cfg(not(target_os = "macos"))]
pub(super) fn is_high() -> bool {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    under_pressure(system.available_memory(), system.total_memory())
}

#[cfg(any(not(target_os = "macos"), test))]
fn under_pressure(available: u64, total: u64) -> bool {
    const MIB: u64 = 1 << 20;
    if total == 0 {
        return false;
    }
    let reserve = (256 * MIB).max(total / 100 * 6) + 64 * MIB;
    available < reserve.max(total / 100 * 12).max((512 * MIB).min(total / 5))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_elevated_mac_levels_shorten_the_delay() {
        for level in [None, Some(-1), Some(0), Some(1), Some(3), Some(8)] {
            assert!(!elevated(level));
        }
        assert!(elevated(Some(2)));
        assert!(elevated(Some(4)));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires a Mac exposing the kernel pressure reading"]
    fn read_host_pressure() {
        let level = mac_level().expect("kernel pressure reading");
        eprintln!("macOS pressure level {level}");
        assert!(matches!(level, 1 | 2 | 4));
    }

    #[test]
    fn shorten_the_delay_only_under_known_memory_pressure() {
        const MIB: u64 = 1 << 20;
        assert!(!under_pressure(0, 0));
        assert!(under_pressure(310 * MIB, 1024 * MIB));
        assert!(under_pressure(500 * MIB, 3072 * MIB));
        assert!(!under_pressure(513 * MIB, 3072 * MIB));
        assert!(under_pressure(1800 * MIB, 16384 * MIB));
        assert!(!under_pressure(2100 * MIB, 16384 * MIB));
    }
}
