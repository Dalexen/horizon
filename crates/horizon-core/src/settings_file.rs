//! The game's settings files (`options.txt`, `horizon-*.txt`), saved whole.
use std::fs::{self, File, Permissions};
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// Saves `text` as the file `path`, so that a game killed while it saves, a full disk or a power cut
/// leaves the settings as they were rather than none: written beside the file, then moved into its
/// place. A file that already has this text is left alone. A link stays one, and the file it names
/// keeps its permissions.
///
/// Where a file can't be put beside this one or take its place (a folder closed to new files, a file
/// mounted by itself, on Windows one that another program has open), it is written in place.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    let permissions = match File::options().write(true).open(path) {
        Ok(old) => old.metadata()?.permissions(),
        // No settings to lose yet.
        Err(e) if e.kind() == ErrorKind::NotFound => return fs::write(path, text),
        // Closed to writing: it stays as it is.
        Err(e) => return Err(e),
    };
    let Ok(target) = fs::canonicalize(path) else {
        return fs::write(path, text);
    };
    static SAVES: AtomicU32 = AtomicU32::new(0);
    let beside = target.with_file_name(format!(
        ".horizon-settings.{}.{}.new",
        std::process::id(),
        SAVES.fetch_add(1, Ordering::Relaxed)
    ));
    let saved = write_synced(&beside, text, permissions).and_then(|()| fs::rename(&beside, target));
    let Err(e) = saved else {
        return Ok(());
    };
    let _ = fs::remove_file(beside);
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Err(e),
        _ => fs::write(path, text),
    }
}

fn write_synced(path: &Path, text: &str, permissions: Permissions) -> io::Result<()> {
    let mut file = File::create(path)?;
    file.set_permissions(permissions)?;
    file.write_all(text.as_bytes())?;
    // On a Mac `sync_all` also empties the drive's own cache: 20 ms a file, on the game's thread.
    #[cfg(unix)]
    rustix::fs::fsync(&file)?;
    #[cfg(not(unix))]
    file.sync_all()?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    /// Who has the old file open still reads all of it: at no moment is there an empty or
    /// half-written file.
    #[test]
    fn a_save_replaces_the_file_a_link_names_and_never_empties_it() {
        let name = format!("horizon-settings-file-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        let shared = dir.join("shared");
        fs::create_dir_all(&shared).unwrap();
        let (file, link) = (shared.join("options.txt"), dir.join("options.txt"));
        symlink(&file, &link).unwrap();
        write(&link, "fov:0.5\n").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        let mut open = File::open(&file).unwrap();

        write(&link, "fov:0.75\n").unwrap();
        let mut old = String::new();
        open.read_to_string(&mut old).unwrap();
        assert_eq!(old, "fov:0.5\n");
        assert!(link.is_symlink());
        assert_eq!(fs::read_to_string(&file).unwrap(), "fov:0.75\n");
        let saved = fs::metadata(&file).unwrap();
        assert_eq!(saved.mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(&shared).unwrap().count(), 1);

        write(&link, "fov:0.75\n").unwrap();
        assert_eq!(fs::metadata(&file).unwrap().ino(), saved.ino());

        fs::set_permissions(&shared, Permissions::from_mode(0o500)).unwrap();
        write(&link, "fov:1.0\n").unwrap();
        fs::set_permissions(&shared, Permissions::from_mode(0o700)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "fov:1.0\n");
        fs::remove_dir_all(&dir).unwrap();
    }
}
