//! Atomic, owner-only replacement of secret files, with a retained original backup.

use anyhow::{bail, Context, Result};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// A pending private file is removed if writing, syncing, or renaming it fails.
struct PendingFile(PathBuf, bool);

impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.1 {
            let _ = fs::remove_file(&self.0);
        }
    }
}

fn private_file(path: &Path) -> Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).context("cannot create private secret file")
}

/// Replace a regular file via a same-directory rename, retaining its original bytes
/// in a timestamped owner-only backup. Identical content causes no filesystem writes.
pub fn replace(path: &Path, content: &[u8]) -> Result<()> {
    let existing = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_file() => {
            Some(fs::read(path).context("cannot read secret file")?)
        }
        Ok(_) => bail!("secret target must be a regular file, not a symlink or directory"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("cannot inspect secret target"),
    };
    if existing.as_deref() == Some(content) {
        return Ok(());
    }

    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().context("secret target has no file name")?;
    let sibling = |suffix: &str| {
        let mut filename = name.to_os_string();
        filename.push(suffix);
        parent.join(filename)
    };
    let temporary_path = sibling(&format!(".tmp-{}", uuid::Uuid::new_v4()));
    let mut file = private_file(&temporary_path)?;
    let pending = PendingFile(temporary_path, false);
    file.write_all(content).context("cannot write secret replacement")?;
    file.sync_all().context("cannot sync secret replacement")?;
    drop(file);

    // Refuse to replace a newly introduced symlink or a changed target observed
    // while staging. Callers must still serialize concurrent updates to one store.
    match (fs::symlink_metadata(path), existing.as_ref()) {
        (Ok(metadata), Some(original)) if metadata.file_type().is_file() => {
            if fs::read(path).context("cannot recheck secret target")? != *original {
                bail!("secret target changed while preparing replacement");
            }
        }
        (Err(error), None) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => bail!("secret target changed while preparing replacement"),
    }

    if let Some(original) = existing {
        let timestamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%.9fZ");
        let backup_path = sibling(&format!(".backup-{timestamp}-{}", uuid::Uuid::new_v4()));
        let mut file = private_file(&backup_path)?;
        let mut backup = PendingFile(backup_path, false);
        file.write_all(&original).context("cannot write secret backup")?;
        file.sync_all().context("cannot sync secret backup")?;
        drop(file);
        // A complete backup is retained even if the final rename fails.
        backup.1 = true;
    }
    fs::rename(&pending.0, path).context("cannot atomically replace secret file")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Read};

    #[cfg(unix)]
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    #[test]
    fn unchanged_file_is_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.env");
        fs::write(&path, b"FAKE=old\n").unwrap();
        let before = fs::metadata(&path).unwrap();
        replace(&path, b"FAKE=old\n").unwrap();
        let after = fs::metadata(&path).unwrap();
        assert_eq!(before.modified().unwrap(), after.modified().unwrap());
        #[cfg(unix)]
        assert_eq!(before.ino(), after.ino());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn replacement_is_atomic_and_backup_is_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.env");
        fs::write(&path, b"FAKE=old\n").unwrap();
        let mut old = fs::File::open(&path).unwrap();
        #[cfg(unix)]
        let original_inode = old.metadata().unwrap().ino();
        replace(&path, b"FAKE=new\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"FAKE=new\n");
        let mut original = Vec::new();
        old.read_to_end(&mut original).unwrap();
        assert_eq!(original, b"FAKE=old\n");
        #[cfg(unix)]
        {
            let metadata = fs::metadata(&path).unwrap();
            assert_ne!(metadata.ino(), original_inode);
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
        let backups: Vec<_> = fs::read_dir(dir.path()).unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|entry| entry != &path)
            .collect();
        assert_eq!(backups.len(), 1);
        assert!(backups[0].file_name().unwrap().to_string_lossy().contains(".backup-"));
        assert_eq!(fs::read(&backups[0]).unwrap(), b"FAKE=old\n");
        #[cfg(unix)]
        assert_eq!(fs::metadata(&backups[0]).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn new_file_is_private_without_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new.env");
        replace(&path, b"FAKE=value\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"FAKE=value\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn directory_failure_does_not_clobber_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("directory");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), b"FAKE=preserved").unwrap();
        assert!(replace(&path, b"FAKE=new").is_err());
        assert_eq!(fs::read(path.join("keep")).unwrap(), b"FAKE=preserved");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn backup_failure_keeps_original_and_cleans_staged_file() {
        let dir = tempfile::tempdir().unwrap();
        // The target and temporary name fit NAME_MAX=255, while the timestamped
        // backup name exceeds it. This exercises failure after staging, without
        // permissions assumptions that fail when tests run as root.
        let path = dir.path().join("s".repeat(200));
        fs::write(&path, b"FAKE=preserved").unwrap();
        assert!(replace(&path, b"FAKE=new").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"FAKE=preserved");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_failure_does_not_modify_referent() {
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("original");
        let path = dir.path().join("link");
        fs::write(&original, b"FAKE=preserved").unwrap();
        std::os::unix::fs::symlink(&original, &path).unwrap();
        assert!(replace(&path, b"FAKE=new").is_err());
        assert_eq!(fs::read(&original).unwrap(), b"FAKE=preserved");
        assert!(fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
