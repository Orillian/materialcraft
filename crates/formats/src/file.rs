#[cfg(not(target_arch = "wasm32"))]
use crate::{FormatError, Result};

pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base.chars().map(|c| if c.is_alphanumeric() || "._- ".contains(c) { c } else { '_' }).collect();
    let cleaned = cleaned.trim_start_matches('.').to_string();
    if cleaned.is_empty() { "resource".into() } else { cleaned }
}

/// The file stem of an exported output: `pattern` with `$(graph)`, `$(identifier)` and `$(usage)` replaced, sanitized for file systems
pub fn output_name(pattern: &str, graph: &str, identifier: &str, usage: &str) -> String {
    let s = pattern.replace("$(graph)", graph).replace("$(identifier)", identifier).replace("$(usage)", usage);
    safe_file_name(&s)
}

/// Write `bytes` to `path` through a temporary file and a rename, so a failed write never leaves a truncated file behind
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    StagedFile::write(path, bytes)?.publish(true)
}

/// A complete file beside its destination. An abandoned batch cleans up unpublished files on drop.
#[cfg(not(target_arch = "wasm32"))]
pub struct StagedFile {
    destination: std::path::PathBuf,
    temporary: tempfile::TempPath,
}

#[cfg(not(target_arch = "wasm32"))]
impl StagedFile {
    pub fn write(path: &std::path::Path, bytes: &[u8]) -> Result<Self> {
        use std::io::Write;
        let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| std::path::Path::new("."));
        let error = |e: std::io::Error| FormatError::Io(format!("{}: {e}", path.display()));
        let mut file = tempfile::Builder::new().prefix(".materialcraft-").tempfile_in(parent).map_err(error)?;
        file.write_all(bytes).and_then(|_| file.as_file().sync_all()).map_err(error)?;
        Ok(Self { destination: path.to_owned(), temporary: file.into_temp_path() })
    }

    pub fn publish(self, replace: bool) -> Result<()> {
        let result = if replace { self.temporary.persist(&self.destination) } else { self.temporary.persist_noclobber(&self.destination) };
        result.map_err(|error| FormatError::Io(format!("{}: {}", self.destination.display(), error.error)))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::{StagedFile, write_atomic};

    #[test]
    fn batch_outputs_stay_private_until_and_after_publication() -> std::io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("output");
        for replace in [false, true] {
            let staged = StagedFile::write(&path, b"material").map_err(std::io::Error::other)?;
            assert_eq!(std::fs::metadata(&staged.temporary)?.permissions().mode() & 0o077, 0);
            staged.publish(replace).map_err(std::io::Error::other)?;
            assert_eq!(std::fs::metadata(&path)?.permissions().mode() & 0o077, 0);
            assert_eq!(std::fs::read(&path)?, b"material");
        }
        Ok(())
    }

    #[test]
    fn write_atomic_does_not_follow_a_planted_temp_symlink() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("mc-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir)?;
        let target = dir.join("out.png");
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, b"safe")?;
        std::os::unix::fs::symlink(&victim, dir.join("out.png.tmp"))?;
        write_atomic(&target, b"new").map_err(std::io::Error::other)?;
        assert_eq!(std::fs::read(&victim)?, b"safe");
        assert_eq!(std::fs::read(&target)?, b"new");
        let _ = std::fs::remove_dir_all(&dir);
        Ok(())
    }
}
