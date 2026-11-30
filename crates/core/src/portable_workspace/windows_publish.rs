//! Publish verified bytes without replacing an existing Inbox entry.
use cap_primitives::fs::{OpenOptions, OpenOptionsExt};
use std::fs::File;
use std::io;
use std::mem::{align_of, offset_of, size_of, size_of_val};
use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
use std::path::Path;
use windows::Wdk::Storage::FileSystem::{
    FileRenameInformation, NtSetInformationFile, FILE_RENAME_INFORMATION,
};
use windows::Win32::Foundation::{RtlNtStatusToDosError, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{DELETE, FILE_SHARE_READ};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

/// Keep the verified staging file writable only through its original handle.
pub(super) fn prepare(options: &mut OpenOptions) {
    options
        .read(true)
        .write(true)
        .access_mode(GENERIC_READ.0 | GENERIC_WRITE.0 | DELETE.0)
        .share_mode(FILE_SHARE_READ.0);
}

pub(super) fn rename_inbox_file(file: &File, inbox: &File, target: &Path) -> io::Result<()> {
    let name: Vec<_> = target.as_os_str().encode_wide().collect();
    if target.file_name() != Some(target.as_os_str())
        || name.contains(&0)
        || name.contains(&u16::from(b':'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected an Inbox file name",
        ));
    }
    let name_bytes = size_of_val(name.as_slice());
    let name_offset = offset_of!(FILE_RENAME_INFORMATION, FileName);
    let info_len = name_offset
        .checked_add(name_bytes)
        .and_then(|len| u32::try_from(len.max(size_of::<FILE_RENAME_INFORMATION>())).ok())
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "Inbox file name is too long")
        })?;

    // The NT structure ends in a variable-length WCHAR array. Zeroed,
    // pointer-aligned storage sets ReplaceIfExists to FALSE on both 32/64 bit.
    const {
        assert!(align_of::<usize>() >= align_of::<FILE_RENAME_INFORMATION>());
    }
    let mut storage = vec![0usize; (info_len as usize).div_ceil(size_of::<usize>())];
    let raw = storage.as_mut_ptr().cast::<u8>();
    let mut result = IO_STATUS_BLOCK::default();
    // SAFETY: the buffer contains a full, aligned header and room for every
    // UTF-16 unit. Both handles and the buffer outlive this synchronous call.
    let status = unsafe {
        let header = raw.cast::<FILE_RENAME_INFORMATION>();
        (*header).RootDirectory = HANDLE(inbox.as_raw_handle());
        (*header).FileNameLength = name_bytes as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), raw.add(name_offset).cast(), name.len());
        NtSetInformationFile(
            HANDLE(file.as_raw_handle()),
            &mut result,
            raw.cast(),
            info_len,
            FileRenameInformation,
        )
    };
    if status.is_err() {
        // Preserve Win32 error kinds (in particular AlreadyExists for a race).
        return Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ));
    }
    Ok(())
}
