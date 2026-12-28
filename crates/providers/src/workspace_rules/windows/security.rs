//! Security descriptors are applied in the create call. Never chmod an inherited file after writing.
use super::{denied, private};
use chausar_kernel::Result;
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{addr_of_mut, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::{Authorization::*, *},
    System::{
        SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE},
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

pub(super) struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        // SAFETY: Both descriptor constructors transfer one LocalAlloc allocation.
        unsafe { LocalFree(self.0) };
    }
}

impl Descriptor {
    pub(super) fn new(directory: bool) -> Result<Self> {
        // OW is the owner of this object. Protect the DACL even under an inheritable parent.
        let policy = if directory { "D:P(A;OICI;FA;;;OW)" } else { "D:P(A;;FA;;;OW)" };
        Self::from_policy(policy)
    }

    #[allow(unsafe_code)]
    fn from_policy(policy: &str) -> Result<Self> {
        let policy: Vec<_> = policy.encode_utf16().chain([0]).collect();
        let mut descriptor = null_mut();
        // SAFETY: The terminated input and output slot live until conversion returns.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                policy.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
        Ok(Self(descriptor))
    }

    pub(super) fn raw(&self) -> *const SECURITY_DESCRIPTOR {
        self.0.cast()
    }
}

#[repr(C)]
struct User {
    token: TOKEN_USER,
    // TOKEN_USER points into this same buffer. Keep it at a stable address.
    sid: [u8; SECURITY_MAX_SID_SIZE as usize],
}

#[allow(unsafe_code)]
fn user() -> Result<Box<User>> {
    let mut handle = null_mut();
    let mut data = Box::new(User { token: TOKEN_USER::default(), sid: [0; SECURITY_MAX_SID_SIZE as usize] });
    // SAFETY: Query the current process only. On success take ownership of the returned token
    // exactly once, and supply an aligned TOKEN_USER buffer with room for the entire SID.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut handle) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let token = OwnedHandle::from_raw_handle(handle);
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            addr_of_mut!(*data).cast(),
            size_of::<User>() as u32,
            &mut 0,
        ) == 0
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    Ok(data)
}

#[allow(unsafe_code)]
pub(super) fn check(file: &File, parent: bool) -> Result<()> {
    let mut owner = null_mut();
    let mut raw = null_mut();
    let me = user()?;
    // SAFETY: The returned owner points into the live descriptor. The other SID points
    // into the current process token buffer. Both are kept alive throughout the comparison.
    unsafe {
        let error = GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut raw,
        );
        if error != 0 {
            return Err(denied().detail(error));
        }
        let descriptor = Descriptor(raw);
        if owner.is_null() || EqualSid(owner, me.token.User.Sid) == 0 {
            return Err(denied());
        }
        check_access(&descriptor, &me, parent)
    }
}

#[allow(unsafe_code)]
fn check_access(descriptor: &Descriptor, me: &User, parent: bool) -> Result<()> {
    let mut acl = null_mut();
    let mut present = 0;
    // SAFETY: The ACL returned by Windows is borrowed from the descriptor. GetAce indexes
    // a validated ACL. Inspect only ordinary allow ACEs after checking the SID bounds.
    unsafe {
        if GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut acl, &mut 0) == 0
            || present == 0
            || acl.is_null()
            || IsValidAcl(acl) == 0
        {
            return Err(denied());
        }
        let mut control = 0;
        if GetSecurityDescriptorControl(descriptor.0, &mut control, &mut 0) == 0
            || (!parent && control & SE_DACL_PROTECTED == 0)
        {
            return Err(private());
        }
        for i in 0..u32::from((*acl).AceCount) {
            let mut ptr = null_mut();
            if GetAce(acl, i, &mut ptr) == 0 {
                return Err(denied());
            }
            let header = *ptr.cast::<ACE_HEADER>();
            if u32::from(header.AceType) == ACCESS_DENIED_ACE_TYPE {
                continue;
            }
            if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE || header.AceSize < 16 {
                return Err(denied());
            }
            let ace = ptr.cast::<ACCESS_ALLOWED_ACE>();
            let sid = addr_of_mut!((*ace).SidStart).cast();
            if 16 + 4 * u16::from(*GetSidSubAuthorityCount(sid)) > header.AceSize || IsValidSid(sid) == 0 {
                return Err(denied());
            }
            if EqualSid(me.token.User.Sid, sid) != 0 || IsWellKnownSid(sid, WinCreatorOwnerRightsSid) != 0 {
                continue;
            }
            // Normal Windows profile directories give SYSTEM and local administrators control.
            // Neither exception applies to a rules file, its drafts or the recovery directory.
            if !parent {
                return Err(private());
            }
            use windows_sys::Win32::Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ};
            if (*ace).Mask & !(FILE_GENERIC_READ | FILE_GENERIC_EXECUTE) != 0
                && IsWellKnownSid(sid, WinLocalSystemSid) == 0
                && IsWellKnownSid(sid, WinBuiltinAdministratorsSid) == 0
            {
                return Err(denied());
            }
        }
    }
    Ok(())
}

#[test]
fn protected_dacl_cannot_delegate_to_other_accounts_or_leave_parents_writable() {
    let me = user().unwrap();
    let accepts =
        |policy: &str, parent| check_access(&Descriptor::from_policy(policy).unwrap(), &me, parent).is_ok();
    assert!(accepts("D:P(A;;FA;;;OW)", false));
    assert!(!accepts("D:(A;;FA;;;OW)", false));
    assert!(!accepts("D:P(A;;FA;;;OW)(A;;FR;;;WD)", false));
    assert!(!accepts("D:P(A;;FA;;;OW)(A;;FA;;;SY)", false));
    assert!(accepts("D:P(A;;FA;;;OW)(A;;FA;;;SY)(A;;FA;;;BA)", true));
    assert!(!accepts("D:P(A;;FA;;;OW)(A;;FW;;;WD)", true));
    assert!(!accepts("D:P(A;;FA;;;OW)(A;;WD;;;BU)", true));
}
