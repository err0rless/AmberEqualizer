//! Reading and writing files without losing what is in them.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::tr;

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    /// The file was unreadable and has been moved aside.
    Corrupt {
        backup: PathBuf,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Corrupt { backup } => f.write_str(&tr!(
                "파일이 손상되어 따로 보관했습니다: {}",
                "The file was damaged and has been set aside: {}",
                backup.display()
            )),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Repeats an access for a moment if another program has the file open.
pub fn patiently<T>(mut access: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION
    let in_use = |e: &io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33));
    for _ in 0..5 {
        match access() {
            Err(e) if in_use(&e) => std::thread::sleep(Duration::from_millis(4)),
            result => return result,
        }
    }
    access()
}

/// Replaces a file. Whatever happens in between, even a power failure, either the
/// old or the new content is there.
pub fn write_file(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut temporary = OsString::from(path);
    temporary.push(".tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(content)?;
    // Without this the new name can reach the disk before the content.
    file.sync_all()?;
    drop(file);
    patiently(|| fs::rename(&temporary, path))
}

/// Renames a file so that it is not overwritten and returns its new path.
pub fn set_aside(path: &Path) -> io::Result<PathBuf> {
    let backup = (1..)
        .map(|n| path.with_extension(format!("backup{n}.json")))
        .find(|backup| !backup.exists())
        .expect("the range is endless");
    fs::rename(path, &backup)?;
    Ok(backup)
}

/// Reads a JSON file. A missing file is `None`, a broken one is moved aside so
/// that the next save does not destroy it.
pub fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<Option<T>, LoadError> {
    let bytes = match patiently(|| fs::read(path)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice(&bytes) {
        Ok(value) => Ok(Some(value)),
        Err(_) => Err(LoadError::Corrupt {
            backup: set_aside(path)?,
        }),
    }
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    write_file(path, &serde_json::to_vec_pretty(value)?)
}
