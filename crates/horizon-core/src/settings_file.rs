//! The game's settings files (`options.txt`, `horizon-*.txt`), saved whole.
use std::fs::{self, File, Metadata};
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

static SAVES: AtomicU32 = AtomicU32::new(0);

/// Saves `text` as the file `path`, so that a game killed while it saves, a full disk or a power cut
/// leaves the settings as they were rather than none: written beside the file, then moved into its
/// place. A file that already has this text is left alone. A link stays one, and the file it names
/// keeps its permissions, owner and group.
///
/// Where a file can't be put beside this one or take its place (a folder closed to new files, a file
/// with a second name or mounted by itself, on Windows one that another program has open), it is
/// written in place.
pub fn write(path: &Path, text: &str) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    let old = match File::options().write(true).open(path) {
        Ok(old) => Some(old.metadata()?),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        // Closed to writing: it stays as it is.
        Err(e) => return Err(e),
    };
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        // A link to a file that isn't there yet.
        Err(_) if path.is_symlink() => return fs::write(path, text),
        Err(_) => path.to_owned(),
    };
    if replace(&target, old.as_ref(), text)? {
        return Ok(());
    }
    fs::write(path, text)
}

/// Whether `target` was replaced. An error is one that writing in place would meet too, after it had
/// emptied the file.
fn replace(target: &Path, old: Option<&Metadata>, text: &str) -> io::Result<bool> {
    let beside = target.with_file_name(beside_name(SAVES.fetch_add(1, Ordering::Relaxed)));
    // One that a killed game left. A link that waits here is not followed.
    let _ = fs::remove_file(&beside);
    let file = match File::create_new(&beside) {
        Ok(file) => file,
        Err(e) if matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) => {
            return Err(e);
        }
        Err(_) => return Ok(false),
    };
    let replaced = fill(file, old, text).map(|alike| alike && fs::rename(&beside, target).is_ok());
    if !matches!(replaced, Ok(true)) {
        let _ = fs::remove_file(&beside);
    }
    replaced
}

fn beside_name(save: u32) -> String {
    format!(".horizon-settings.{}.{save}.new", std::process::id())
}

/// Writes the new file, or answers false if it can't stand for the `old` one.
fn fill(mut file: File, old: Option<&Metadata>, text: &str) -> io::Result<bool> {
    if let Some(old) = old
        && !(can_stand_for(old, &file.metadata()?)
            && file.set_permissions(old.permissions()).is_ok())
    {
        return Ok(false);
    }
    file.write_all(text.as_bytes())?;
    // On a Mac `sync_all` also empties the drive's own cache: 20 ms a file, on the game's thread.
    #[cfg(unix)]
    rustix::fs::fsync(&file)?;
    #[cfg(not(unix))]
    file.sync_all()?;
    Ok(true)
}

/// A file with a second name would keep the old text under that one.
#[cfg(unix)]
fn can_stand_for(old: &Metadata, new: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    old.nlink() == 1 && (old.uid(), old.gid()) == (new.uid(), new.gid())
}

#[cfg(not(unix))]
fn can_stand_for(_: &Metadata, _: &Metadata) -> bool {
    true
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs::Permissions;
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    fn scratch(name: &str) -> std::path::PathBuf {
        let name = format!("horizon-settings-file-{name}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Who has the old file open still reads all of it: at no moment is there an empty or
    /// half-written file.
    #[test]
    fn a_save_replaces_the_file_a_link_names_and_never_empties_it() {
        let dir = scratch("link");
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

    #[test]
    fn a_save_follows_a_second_name_but_no_link_left_beside_the_file() {
        let dir = scratch("names");
        let (file, second, other) = (dir.join("a.txt"), dir.join("b.txt"), dir.join("other"));
        fs::write(&file, "fov:0.5\n").unwrap();
        fs::write(&other, "not a setting").unwrap();
        let next = SAVES.load(Ordering::Relaxed);
        for save in next..next + 8 {
            symlink(&other, dir.join(beside_name(save))).unwrap();
        }
        write(&file, "fov:0.75\n").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "fov:0.75\n");
        assert!(!file.is_symlink());
        assert_eq!(fs::read_to_string(&other).unwrap(), "not a setting");

        fs::hard_link(&file, &second).unwrap();
        write(&file, "fov:1.0\n").unwrap();
        assert_eq!(fs::read_to_string(&second).unwrap(), "fov:1.0\n");
        fs::remove_dir_all(&dir).unwrap();
    }
}
