use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::Path;

use sotto_cli::error::{Error, Result};
use uuid::Uuid;

pub(super) fn read_id(path: &Path, project_root: &Path) -> Result<String> {
    const MAX_BYTES: usize = 38; // A hyphenated UUID followed by CRLF.

    let invalid_path = || {
        Error::Input(
            "Worker file must be an absolute path to a regular file outside this checkout".into(),
        )
    };
    let invalid_id = || Error::Input("Worker file must contain one canonical UUID".into());

    if !path.is_absolute() {
        return Err(invalid_path());
    }
    let name = path.file_name().ok_or_else(invalid_path)?;
    let parent = path.parent().ok_or_else(invalid_path)?;
    let parent = fs::canonicalize(parent).map_err(|_| invalid_path())?;
    let resolved = parent.join(name);
    if resolved.starts_with(project_root)
        || !fs::symlink_metadata(path)
            .map_err(|_| invalid_path())?
            .is_file()
    {
        return Err(invalid_path());
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use nix::libc::{O_NOFOLLOW, O_NONBLOCK};
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(O_NOFOLLOW | O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(resolved).map_err(|_| invalid_path())?;
    if !file.metadata().map_err(|_| invalid_path())?.is_file() {
        return Err(invalid_path());
    }

    let mut bytes = Vec::new();
    file.take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Input("Could not read worker file".into()))?;
    if bytes.len() > MAX_BYTES {
        return Err(invalid_id());
    }
    let contents = std::str::from_utf8(&bytes).map_err(|_| invalid_id())?;
    let id = contents
        .strip_suffix("\r\n")
        .or_else(|| contents.strip_suffix('\n'))
        .unwrap_or(contents);
    let canonical = Uuid::parse_str(id).map_err(|_| invalid_id())?.to_string();
    if id != canonical {
        return Err(invalid_id());
    }
    Ok(canonical)
}
