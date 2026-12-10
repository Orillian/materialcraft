//! Publish beneath the open workspace directory without losing a Windows share prefix
use cap_std::fs::Dir;
use std::{
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
};

/// Resolve intermediate components through the capability and keep the parent open through the operation.
pub(super) fn with_parent<T>(root: &Dir, relative: &Path, operation: impl FnOnce(&Path, &OsStr) -> io::Result<T>) -> io::Result<T> {
    let name = relative.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    let parent = relative.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dir = root.open_dir(parent)?.into_std_file();
    let absolute = winx::file::get_file_path(&dir)?;
    operation(&absolute, name)
}

pub(super) fn rename(root: &Dir, stage: &Path, destination: &Path) -> io::Result<()> {
    if stage.parent() != destination.parent() {
        return Err(io::ErrorKind::InvalidInput.into());
    }

    let target = destination.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    with_parent(root, stage, |parent, name| fs::rename(parent.join(name), parent.join(target)))
}

pub(super) fn create_dirs(root: &Dir, path: &Path) -> io::Result<()> {
    let mut prefix = PathBuf::new();
    for part in path.components() {
        let Component::Normal(name) = part else { return Err(io::ErrorKind::InvalidInput.into()) };
        prefix.push(name);
        match root.open_dir(&prefix) {
            Ok(_) => continue,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        match with_parent(root, &prefix, |parent, name| fs::create_dir(parent.join(name))) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                root.open_dir(&prefix)?;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
