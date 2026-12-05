use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use zeroize::Zeroizing;

use super::invalid;

const MAX_STATE: u64 = 1024 * 1024;

pub(super) struct Storage {
    directory: PathBuf,
    _lock: File,
}

impl Storage {
    pub(super) fn open(directory: PathBuf) -> io::Result<Self> {
        let info = fs::symlink_metadata(&directory).map_err(|_| {
            invalid("create MIRA_ACME_STATE_DIR as a private directory with mode 0700")
        })?;
        if !info.is_dir() || info.permissions().mode() & 0o777 != 0o700 {
            return Err(invalid(
                "MIRA_ACME_STATE_DIR must be a directory with mode 0700",
            ));
        }
        let lock_path = directory.join("instance.lock");
        let lock = match new_file(&lock_path) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                check_file(&fs::symlink_metadata(&lock_path)?)?;
                OpenOptions::new().read(true).write(true).open(lock_path)?
            }
            result => result?,
        };
        lock.try_lock()
            .map_err(|_| invalid("MIRA_ACME_STATE_DIR is already in use or cannot be locked"))?;
        Ok(Self {
            directory,
            _lock: lock,
        })
    }

    pub(super) fn read(&self, name: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let path = self.directory.join(name);
        match fs::symlink_metadata(&path) {
            Ok(info) => check_file(&info)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut contents = Zeroizing::new(Vec::new());
        File::open(path)?
            .take(MAX_STATE + 1)
            .read_to_end(&mut contents)?;
        if contents.len() as u64 > MAX_STATE {
            return Err(invalid("ACME state file exceeds its size limit"));
        }
        Ok(Some(contents))
    }

    pub(super) fn replace(&self, name: &str, contents: &[u8]) -> io::Result<()> {
        if contents.len() as u64 > MAX_STATE {
            return Err(invalid("ACME state exceeds its size limit"));
        }
        // A single process owns the directory. Remove a temporary file from a
        // previous interrupted write while retaining the last complete record.
        let temporary = self.directory.join("pending");
        match fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut file = new_file(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(temporary, self.directory.join(name))?;
        File::open(&self.directory)?.sync_all()
    }
}

fn check_file(info: &fs::Metadata) -> io::Result<()> {
    if !info.is_file() || info.nlink() != 1 || info.permissions().mode() & 0o777 != 0o600 {
        return Err(invalid("ACME state must use regular files with mode 0600"));
    }
    Ok(())
}

fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}
