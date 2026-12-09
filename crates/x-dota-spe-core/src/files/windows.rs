use super::sort_entries;
use crate::{model::FileEntry, path_guard};
use anyhow::{bail, ensure, Context, Result};
use std::{
    ffi::OsStr,
    fs::{File, OpenOptions},
    io,
    mem::{offset_of, size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Component, Path, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::{
    Wdk::{
        Foundation::OBJECT_ATTRIBUTES,
        Storage::FileSystem::{
            FileRenameInformation, NtCreateFile, NtSetInformationFile, FILE_CREATE,
            FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_OPEN, FILE_OPEN_REPARSE_POINT,
            FILE_SYNCHRONOUS_IO_NONALERT,
        },
    },
    Win32::{
        Foundation::{RtlNtStatusToDosError, ERROR_NO_MORE_FILES, HANDLE, UNICODE_STRING},
        Storage::FileSystem::{
            FileDispositionInfo, FileFullDirectoryInfo, GetFileInformationByHandleEx,
            GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            FILE_FULL_DIR_INFO, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_LIST_DIRECTORY,
            FILE_READ_ATTRIBUTES, FILE_RENAME_INFO, FILE_SHARE_READ, FILE_SHARE_WRITE,
            FILE_TRAVERSE, SYNCHRONIZE, VOLUME_NAME_NONE,
        },
        System::IO::IO_STATUS_BLOCK,
    },
};

const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const DIRECTORY_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_TRAVERSE | FILE_READ_ATTRIBUTES;
const DIRECTORY_SHARE: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE;
const MAX_COMPONENT: usize = 255;
const WIN32_EPOCH: i64 = 116_444_736_000_000_000;

fn nt_result(status: i32) -> io::Result<()> {
    if status < 0 {
        // SAFETY: The conversion accepts any NTSTATUS value.
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    } else {
        Ok(())
    }
}

fn open_at(
    parent: &File,
    name: &OsStr,
    access: u32,
    share: u32,
    disposition: u32,
    options: u32,
) -> io::Result<File> {
    let mut units: Vec<u16> = name.encode_wide().collect();
    if units.is_empty()
        || units.len() > MAX_COMPONENT
        || units.iter().any(|&c| matches!(c, 0 | 0x2f | 0x5c | 0x3a))
        || units == [0x2e]
        || units == [0x2e, 0x2e]
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid file name",
        ));
    }
    let bytes = (units.len() * size_of::<u16>()) as u16;
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: units.as_mut_ptr(),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: null(),
        SecurityQualityOfService: null(),
    };
    let mut handle = null_mut();
    // SAFETY: NtCreateFile gets a live parent, a counted name with a single
    // component, and a writable IO_STATUS_BLOCK and output handle.
    let status = unsafe {
        let mut io_status: IO_STATUS_BLOCK = std::mem::zeroed();
        NtCreateFile(
            &mut handle,
            access | SYNCHRONIZE,
            &attributes,
            &mut io_status,
            null(),
            FILE_ATTRIBUTE_NORMAL,
            share,
            disposition,
            options | FILE_SYNCHRONOUS_IO_NONALERT | FILE_OPEN_REPARSE_POINT,
            null(),
            0,
        )
    };
    nt_result(status)?;
    // SAFETY: Successful NtCreateFile transfers ownership of its output handle.
    Ok(unsafe { File::from_raw_handle(handle) })
}

fn open_directory_at(parent: &File, name: &OsStr) -> Result<File> {
    let directory = open_at(
        parent,
        name,
        DIRECTORY_ACCESS,
        DIRECTORY_SHARE,
        FILE_OPEN,
        FILE_DIRECTORY_FILE,
    )?;
    ensure!(
        directory.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "reparse points are not allowed"
    );
    Ok(directory)
}

fn directory(root: &Path, parts: &[&str]) -> Result<File> {
    // Start at the volume or share and traverse relative to open handles.
    // Opening the configured root as one string could follow a junction
    // substituted for one of its ancestors after the profile was saved.
    let mut components = root.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        bail!("a Windows drive or UNC share is required");
    };
    ensure!(
        matches!(
            prefix.kind(),
            Prefix::Disk(_) | Prefix::VerbatimDisk(_) | Prefix::UNC(..) | Prefix::VerbatimUNC(..)
        ) && matches!(components.next(), Some(Component::RootDir)),
        "an absolute Windows directory is required"
    );
    let mut anchor = prefix.as_os_str().to_os_string();
    anchor.push("\\");
    let mut directory = OpenOptions::new()
        .access_mode(DIRECTORY_ACCESS | SYNCHRONIZE)
        .share_mode(DIRECTORY_SHARE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&anchor)?;
    let metadata = directory.metadata()?;
    ensure!(
        metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "the Windows drive or UNC share is not a plain directory"
    );
    for component in components {
        let Component::Normal(name) = component else {
            bail!("invalid component in shared directory");
        };
        directory = open_directory_at(&directory, name)?;
    }
    for part in parts {
        directory = open_directory_at(&directory, OsStr::new(part))?;
    }
    Ok(directory)
}

fn components(path: &str) -> Result<Vec<&str>> {
    let parts = path_guard::components(path).map_err(anyhow::Error::msg)?;
    for part in &parts {
        let folded = part.to_ascii_lowercase();
        let base = folded.split('.').next().unwrap_or_default().trim_end();
        let port = base
            .strip_prefix("com")
            .or_else(|| base.strip_prefix("lpt"));
        ensure!(
            !part.ends_with(['.', ' '])
                && !part
                    .contains(|c: char| c < ' ' || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
                && part.encode_utf16().count() <= MAX_COMPONENT
                && !folded.starts_with(".x-dota-spe-")
                && !matches!(base, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$")
                && !port.is_some_and(|n| {
                    (n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
                        || matches!(n, "¹" | "²" | "³")
                }),
            "invalid or reserved Windows path component"
        );
    }
    Ok(parts)
}

fn parent<'a>(root: &Path, path: &'a str) -> Result<(File, &'a str)> {
    let mut parts = components(path)?;
    let name = parts.pop().context("a file name is required")?;
    Ok((directory(root, &parts)?, name))
}

pub fn open_file(root: &Path, path: &str) -> Result<File> {
    let (parent, name) = parent(root, path)?;
    let file = open_at(
        &parent,
        OsStr::new(name),
        FILE_GENERIC_READ,
        DIRECTORY_SHARE,
        FILE_OPEN,
        FILE_NON_DIRECTORY_FILE,
    )?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "only regular files can be transferred"
    );
    // Normalize the name from the live handle so DOS 8.3 aliases cannot
    // expose reserved staging files.
    let mut normalized = vec![0u16; 32_768];
    // SAFETY: The output points to a UTF-16 buffer of the stated capacity.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            normalized.as_mut_ptr(),
            normalized.len() as u32,
            VOLUME_NAME_NONE,
        )
    } as usize;
    if len == 0 {
        return Err(io::Error::last_os_error().into());
    }
    ensure!(len < normalized.len(), "resolved file name is too long");
    let name = String::from_utf16(
        normalized[..len]
            .rsplit(|&c| c == b'\\' as u16)
            .next()
            .unwrap_or_default(),
    )?;
    components(&name)?;
    Ok(file)
}

pub fn list(root: &Path, path: &str) -> Result<Vec<FileEntry>> {
    let directory = directory(root, &components(path)?)?;
    let mut entries = Vec::new();
    let mut buffer = vec![0u64; 8192];
    loop {
        // SAFETY: The output points to an aligned buffer of the stated size.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                directory.as_raw_handle(),
                FileFullDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(error.into());
        }
        // SAFETY: All bytes belong to the initialized allocation.
        let bytes = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), size_of_val(buffer.as_slice()))
        };
        collect_entries(bytes, path, &mut entries)?;
    }
    sort_entries(&mut entries);
    Ok(entries)
}

fn collect_entries(mut bytes: &[u8], path: &str, entries: &mut Vec<FileEntry>) -> Result<()> {
    let name_offset = offset_of!(FILE_FULL_DIR_INFO, FileName);
    loop {
        ensure!(
            bytes.len() >= size_of::<FILE_FULL_DIR_INFO>(),
            "invalid directory record"
        );
        // SAFETY: The bounds above cover the header, which has no invalid bit patterns.
        let entry = unsafe { bytes.as_ptr().cast::<FILE_FULL_DIR_INFO>().read_unaligned() };
        let next = entry.NextEntryOffset as usize;
        let name_len = entry.FileNameLength as usize;
        let record_size = if next == 0 { bytes.len() } else { next };
        ensure!(
            record_size <= bytes.len()
                && name_len % size_of::<u16>() == 0
                && name_offset
                    .checked_add(name_len)
                    .is_some_and(|end| end <= record_size),
            "invalid directory record"
        );
        if entry.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
            let units: Vec<_> = bytes[name_offset..][..name_len]
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            if let Ok(name) = String::from_utf16(&units) {
                if !name.is_empty() && components(&name).is_ok() {
                    entries.push(FileEntry {
                        path: if path.is_empty() {
                            name.clone()
                        } else {
                            format!("{path}/{name}")
                        },
                        name,
                        is_directory: entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
                        size: entry.EndOfFile.max(0) as u64,
                        modified_seconds: (entry.LastWriteTime.saturating_sub(WIN32_EPOCH).max(0)
                            / 10_000_000) as u64,
                    });
                }
            }
        }
        if next == 0 {
            return Ok(());
        }
        bytes = &bytes[next..];
    }
}

#[repr(C)]
struct RenameInfo {
    flags: u32,
    root: HANDLE,
    name_bytes: u32,
    name: [u16; MAX_COMPONENT + 1],
}

const _: () = assert!(offset_of!(RenameInfo, name) == offset_of!(FILE_RENAME_INFO, FileName));

struct StagedFile {
    file: File,
    committed: bool,
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        // SAFETY: The open file grants DELETE access. The pointer and size
        // describe the documented input for FileDispositionInfo.
        unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            );
        }
    }
}

pub struct Incoming {
    _parent: File,
    staged: Option<StagedFile>,
    name: String,
    pub file: Option<File>,
}

impl Incoming {
    pub fn create(root: &Path, path: &str) -> Result<Self> {
        let (parent, name) = parent(root, path)?;
        match open_at(&parent, OsStr::new(name), 0, DIRECTORY_SHARE, FILE_OPEN, 0) {
            Ok(_) => bail!("destination already exists; choose a different name"),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let temp = format!(".x-dota-spe-{}.part", uuid::Uuid::new_v4());
        let staged = StagedFile {
            file: open_at(
                &parent,
                OsStr::new(&temp),
                FILE_GENERIC_WRITE | DELETE,
                0,
                FILE_CREATE,
                FILE_NON_DIRECTORY_FILE,
            )?,
            committed: false,
        };
        let file = staged.file.try_clone()?;
        Ok(Self {
            _parent: parent,
            staged: Some(staged),
            name: name.to_owned(),
            file: Some(file),
        })
    }

    pub fn commit(&mut self) -> Result<()> {
        let staged = self.staged.as_ref().context("missing temporary file")?;
        let mut rename = RenameInfo {
            flags: 0,
            root: null_mut(),
            name_bytes: 0,
            name: [0; MAX_COMPONENT + 1],
        };
        for (slot, unit) in rename.name.iter_mut().zip(self.name.encode_utf16()) {
            *slot = unit;
            rename.name_bytes += size_of::<u16>() as u32;
        }
        // A simple name and a null root rename the open file in place.
        // SAFETY: The source handle and single-component rename buffer
        // remain valid through the call.
        let status = unsafe {
            let mut io_status: IO_STATUS_BLOCK = std::mem::zeroed();
            NtSetInformationFile(
                staged.file.as_raw_handle(),
                &mut io_status,
                (&rename as *const RenameInfo).cast(),
                size_of::<RenameInfo>() as u32,
                FileRenameInformation,
            )
        };
        nt_result(status)?;
        // The rename published this exact handle without replacing a file.
        // Disarm staging cleanup and close the exclusive handle.
        let mut staged = self.staged.take().expect("staging handle checked above");
        staged.committed = true;
        self.file.take();
        Ok(())
    }
}
