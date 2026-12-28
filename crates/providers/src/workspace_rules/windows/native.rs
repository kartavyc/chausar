//! Only the drive root is opened by path. All subsequent names are one component relative
//! to a held directory handle. Renames and deletions operate on the checked file handle.
use super::{conflict, denied, security};
use chausar_kernel::Result;
use std::{
    fs::File,
    io,
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FILE_CREATE, FILE_DIRECTORY_FILE, FILE_DISPOSITION_INFORMATION, FILE_NON_DIRECTORY_FILE,
            FILE_OPEN, FILE_OPEN_IF, FILE_OPEN_REPARSE_POINT, FILE_RENAME_INFORMATION,
            FILE_SYNCHRONOUS_IO_NONALERT, FileDispositionInformation, FileRenameInformation, NtCreateFile,
            NtSetInformationFile,
        },
    },
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{
            IO::IO_STATUS_BLOCK, SystemServices::FILE_PERSISTENT_ACLS, WindowsProgramming::DRIVE_FIXED,
        },
    },
};

#[allow(unsafe_code)]
pub(super) fn drive(letter: u8) -> Result<File> {
    let path = format!("{}:\\", char::from(letter));
    let name: Vec<_> = path.encode_utf16().chain([0]).collect();
    let drive = File::options()
        .access_mode(FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut flags = 0;
    let mut fs = [0u16; 32];
    // SAFETY: name is terminated, drive is open and the output capacity is in UTF-16 units.
    if unsafe {
        GetDriveTypeW(name.as_ptr()) != DRIVE_FIXED
            || GetVolumeInformationByHandleW(
                drive.as_raw_handle(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut flags,
                fs.as_mut_ptr(),
                fs.len() as u32,
            ) == 0
    } || flags & FILE_PERSISTENT_ACLS == 0
        || !fs.iter().copied().take(5).eq("NTFS\0".encode_utf16())
    {
        return Err(chausar_kernel::Error::unavailable(
            "Workspace instructions on Windows need a local NTFS drive.",
        ));
    }
    info(&drive, true)?;
    Ok(drive)
}

pub(super) enum Open {
    Ancestor,
    Home,
    Directory,
    Stage(bool),
    Read,
    Edit,
    Create,
    Lock,
}

fn status_error(status: NTSTATUS) -> chausar_kernel::Error {
    match status {
        STATUS_OBJECT_NAME_COLLISION | STATUS_SHARING_VIOLATION | STATUS_DELETE_PENDING => conflict(),
        _ => denied().detail(format!("NTSTATUS {status:#x}")),
    }
}

#[allow(unsafe_code)]
pub(super) fn open(parent: &File, name: &str, mode: Open) -> Result<Option<File>> {
    if name.is_empty() || name.ends_with(['.', ' ']) || name.contains(['/', '\\', ':', '\0']) {
        return Err(denied());
    }
    let mut wide: Vec<_> = name.encode_utf16().collect();
    if wide.len() > 255 {
        return Err(denied());
    }
    let bytes = (wide.len() * 2) as u16;
    let name = UNICODE_STRING { Length: bytes, MaximumLength: bytes, Buffer: wide.as_mut_ptr() };
    let directory = matches!(mode, Open::Ancestor | Open::Home | Open::Directory | Open::Stage(_));
    let disposition = match mode {
        Open::Directory | Open::Stage(true) | Open::Lock => FILE_OPEN_IF,
        Open::Create => FILE_CREATE,
        _ => FILE_OPEN,
    };
    let (access, share) = match mode {
        Open::Ancestor => {
            (FILE_TRAVERSE | FILE_READ_ATTRIBUTES | SYNCHRONIZE, FILE_SHARE_READ | FILE_SHARE_WRITE)
        }
        Open::Home | Open::Directory | Open::Stage(_) => {
            (FILE_GENERIC_READ | FILE_TRAVERSE, FILE_SHARE_READ | FILE_SHARE_WRITE)
        }
        Open::Read => (FILE_GENERIC_READ, FILE_SHARE_READ),
        Open::Edit => (FILE_GENERIC_READ | DELETE, 0),
        Open::Create => (FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE, 0),
        Open::Lock => (FILE_GENERIC_READ, 0),
    };
    let descriptor = (disposition != FILE_OPEN).then(|| security::Descriptor::new(directory)).transpose()?;
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
        SecurityDescriptor: descriptor.as_ref().map_or(null(), security::Descriptor::raw),
        ..Default::default()
    };
    let options = FILE_OPEN_REPARSE_POINT
        | FILE_SYNCHRONOUS_IO_NONALERT
        | if directory { FILE_DIRECTORY_FILE } else { FILE_NON_DIRECTORY_FILE };
    let mut handle = null_mut();
    // SAFETY: Name, descriptor and parent are live for this synchronous request. The IO status
    // block and handle are writable outputs. No EA or allocation buffer is supplied.
    let status = unsafe {
        NtCreateFile(
            &mut handle,
            access,
            &attributes,
            &mut IO_STATUS_BLOCK::default(),
            null(),
            FILE_ATTRIBUTE_NORMAL,
            share,
            disposition,
            options,
            null(),
            0,
        )
    };
    if status == STATUS_OBJECT_NAME_NOT_FOUND && disposition == FILE_OPEN {
        return Ok(None);
    }
    if status != STATUS_SUCCESS {
        return Err(status_error(status));
    }
    // SAFETY: A successful NtCreateFile gives the caller exactly one owned file handle.
    let file = unsafe { File::from_raw_handle(handle) };
    info(&file, directory)?;
    if directory && !matches!(mode, Open::Ancestor) {
        // A case-sensitive directory can hide a second copy of a reserved Windows name.
        let mut flags = FILE_CASE_SENSITIVE_INFO::default();
        // SAFETY: The information class matches the writable structure and its byte size.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileCaseSensitiveInfo,
                std::ptr::addr_of_mut!(flags).cast(),
                size_of_val(&flags) as u32,
            )
        } == 0
            || flags.Flags != 0
        {
            return Err(denied());
        }
    }
    if !matches!(mode, Open::Ancestor) {
        security::check(&file, matches!(mode, Open::Home | Open::Directory))?;
    }
    Ok(Some(file))
}

#[allow(unsafe_code)]
pub(super) fn info(file: &File, directory: bool) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: Both arguments are live and info is an initialized, writable structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DEVICE) != 0
        || (info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || (!directory && info.nNumberOfLinks != 1)
    {
        return Err(denied());
    }
    Ok(info)
}

#[allow(unsafe_code)]
pub(super) fn rename(file: &File, to: &File, name: &str) -> Result<()> {
    // Use the SDK layout and leave ReplaceIfExists false. The longest destination is CLAUDE.md.
    #[repr(C)]
    #[derive(Default)]
    struct Buffer {
        header: FILE_RENAME_INFORMATION,
        extra: [u16; 16],
    }
    if !super::NAMES.contains(&name) {
        return Err(denied());
    }
    let mut data = Buffer::default();
    let wide: Vec<_> = name.encode_utf16().collect();
    let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let bytes = wide.len() * 2;
    if offset + bytes > size_of::<Buffer>() {
        return Err(denied());
    }
    data.header.RootDirectory = to.as_raw_handle();
    data.header.FileNameLength = bytes as u32;
    let buffer = std::ptr::addr_of_mut!(data).cast::<u8>();
    // SAFETY: The aligned buffer covers the header and all name bytes from the SDK offset.
    // Both file handles stay open until the synchronous rename completes.
    let status = unsafe {
        buffer.add(offset).copy_from_nonoverlapping(wide.as_ptr().cast(), bytes);
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut IO_STATUS_BLOCK::default(),
            buffer.cast(),
            (offset + bytes) as u32,
            FileRenameInformation,
        )
    };
    if status != STATUS_SUCCESS {
        return Err(status_error(status));
    }
    Ok(())
}

#[allow(unsafe_code)]
pub(super) fn remove(file: File) -> Result<()> {
    let delete = FILE_DISPOSITION_INFORMATION { DeleteFile: true };
    // SAFETY: The synchronous call borrows this exact handle and fixed-size disposition until return.
    let status = unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut IO_STATUS_BLOCK::default(),
            std::ptr::addr_of!(delete).cast(),
            size_of_val(&delete) as u32,
            FileDispositionInformation,
        )
    };
    if status != STATUS_SUCCESS {
        return Err(status_error(status));
    }
    Ok(())
}
