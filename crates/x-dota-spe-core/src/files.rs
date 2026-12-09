use crate::{model::FileEntry, path_guard};
use anyhow::{bail, Context, Result};
use cap_std::fs::Dir;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::UNIX_EPOCH,
};

/// Every directory component is opened with O_NOFOLLOW, relative to the previous
/// directory FD. Neither a symlink nor a concurrent rename can escape the root.
#[cfg(unix)]
fn open_at(parent: &File, name: &str, flags: i32, mode: u32) -> Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let name = std::ffi::CString::new(name)?;
    let fd = unsafe {
        libc::openat(
            parent.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode as libc::c_uint,
        )
    };
    if fd < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn open_root(root: &Path) -> Result<File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        Ok(std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(root)?)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        bail!("this release supports macOS filesystem access only")
    }
}

pub fn directory(root: &Path, path: &str) -> Result<File> {
    let parts = path_guard::components(path).map_err(anyhow::Error::msg)?;
    let mut current = open_root(root)?;
    for part in parts {
        #[cfg(unix)]
        {
            current = open_at(&current, part, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
        }
        #[cfg(not(unix))]
        {
            let _ = part;
            bail!("unsupported filesystem backend");
        }
    }
    Ok(current)
}

fn parent(root: &Path, path: &str) -> Result<(File, String)> {
    let mut parts = path_guard::components(path).map_err(anyhow::Error::msg)?;
    let name = parts.pop().context("a file name is required")?.to_owned();
    Ok((directory(root, &parts.join("/"))?, name))
}

pub fn open_file(root: &Path, path: &str) -> Result<File> {
    let (parent, name) = parent(root, path)?;
    #[cfg(unix)]
    {
        let file = open_at(&parent, &name, libc::O_RDONLY | libc::O_NONBLOCK, 0)?;
        if !file.metadata()?.is_file() {
            bail!("only regular files can be transferred");
        }
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        let _ = (parent, name);
        bail!("unsupported filesystem backend")
    }
}

pub fn list(root: &Path, path: &str) -> Result<Vec<FileEntry>> {
    let directory = Dir::from_std_file(directory(root, path)?);
    let mut entries = Vec::new();
    for item in directory.entries()? {
        let item = item?;
        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if path_guard::components(&name).is_err() {
            continue;
        }
        let kind = item.file_type()?;
        if kind.is_symlink() || !(kind.is_file() || kind.is_dir()) {
            continue;
        }
        let metadata = item.metadata()?;
        entries.push(FileEntry {
            path: if path.is_empty() {
                name.clone()
            } else {
                format!("{path}/{name}")
            },
            name,
            is_directory: kind.is_dir(),
            size: metadata.len(),
            modified_seconds: metadata
                .modified()
                .ok()
                .and_then(|v| v.into_std().duration_since(UNIX_EPOCH).ok())
                .map(|v| v.as_secs())
                .unwrap_or(0),
        });
    }
    entries.sort_by(|a, b| {
        b.is_directory
            .cmp(&a.is_directory)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(entries)
}

pub fn digest(file: &mut File) -> Result<(u64, String)> {
    file.seek(SeekFrom::Start(0))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 128 * 1024];
    let mut length = 0u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        length += count as u64;
    }
    file.seek(SeekFrom::Start(0))?;
    Ok((length, hex::encode(hash.finalize())))
}

pub struct Incoming {
    parent: Dir,
    temp: String,
    name: String,
    pub file: Option<File>,
}

impl Incoming {
    pub fn create(root: &Path, path: &str) -> Result<Self> {
        let (parent, name) = parent(root, path)?;
        let temp = format!(".x-dota-spe-{}.part", uuid::Uuid::new_v4());
        let dir = Dir::from_std_file(parent.try_clone()?);
        if dir.symlink_metadata(&name).is_ok() {
            bail!("destination already exists; choose a different name");
        }
        #[cfg(unix)]
        let file = open_at(
            &parent,
            &temp,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
            0o600,
        )?;
        #[cfg(not(unix))]
        let file = {
            bail!("unsupported filesystem backend");
        };
        Ok(Self {
            parent: dir,
            temp,
            name,
            file: Some(file),
        })
    }

    pub fn commit(&mut self) -> Result<()> {
        // Hard-link publishes atomically and fails if the destination already exists.
        // It never replaces a file created between the initial check and completion.
        self.parent
            .hard_link(&self.temp, &self.parent, &self.name)?;
        self.parent.remove_file(&self.temp)?;
        self.temp.clear();
        Ok(())
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        self.file.take();
        if !self.temp.is_empty() {
            let _ = self.parent.remove_file(&self.temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn fixture() -> tempfile::TempDir {
        let base =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-data");
        std::fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }

    #[test]
    fn commit_does_not_replace_existing_files_and_drop_cleans_up() {
        let dir = fixture();
        {
            let mut incoming = Incoming::create(dir.path(), "中文.txt").unwrap();
            incoming.file.as_mut().unwrap().write_all(b"hello").unwrap();
            std::fs::write(dir.path().join("中文.txt"), b"keep").unwrap();
            assert!(incoming.commit().is_err());
        }
        assert_eq!(std::fs::read(dir.path().join("中文.txt")).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_directories_and_files() {
        use std::os::unix::fs::symlink;
        let root = fixture();
        let outside = fixture();
        std::fs::write(outside.path().join("secret"), b"private").unwrap();
        symlink(outside.path(), root.path().join("escape")).unwrap();
        symlink(outside.path().join("secret"), root.path().join("link")).unwrap();
        assert!(directory(root.path(), "escape").is_err());
        assert!(open_file(root.path(), "escape/secret").is_err());
        assert!(open_file(root.path(), "link").is_err());
        assert!(Incoming::create(root.path(), "escape/upload").is_err());
        assert!(list(root.path(), "").unwrap().is_empty());
    }
}
