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
/// If the file cannot be replaced atomically, report the error and keep the old contents.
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
        Err(e) if e.kind() == ErrorKind::NotFound && old.is_none() => {
            // Stage a dangling link's first save beside its destination too.
            match fs::read_link(path) {
                Ok(link) => {
                    let target = path.with_file_name(link);
                    if target.is_symlink() {
                        return Err(e);
                    }
                    target
                }
                Err(err) if err.kind() == ErrorKind::NotFound => path.to_owned(),
                Err(err) => return Err(err),
            }
        }
        Err(e) => return Err(e),
    };
    // Never delete an existing sibling, even if a previous process used the same PID.
    for _ in 0..128 {
        let beside = target.with_file_name(beside_name(SAVES.fetch_add(1, Ordering::Relaxed)));
        let file = match File::create_new(&beside) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        };
        let result = fill(file, old.as_ref(), text).and_then(|()| fs::rename(&beside, &target));
        if result.is_err() {
            let _ = fs::remove_file(&beside);
        }
        return result;
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn beside_name(save: u32) -> String {
    format!(".horizon-settings.{}.{save}.new", std::process::id())
}

fn fill(mut file: File, old: Option<&Metadata>, text: &str) -> io::Result<()> {
    if let Some(old) = old {
        if !can_stand_for(old, &file.metadata()?) {
            return Err(io::Error::other("cannot replace shared settings file"));
        }
        file.set_permissions(old.permissions())?;
    }
    file.write_all(text.as_bytes())?;
    // On a Mac `sync_all` also empties the drive's own cache: 20 ms a file, on the game's thread.
    #[cfg(unix)]
    rustix::fs::fsync(&file)?;
    #[cfg(not(unix))]
    file.sync_all()?;
    Ok(())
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
        // A privileged test process can still create files here.
        let probe = shared.join("probe");
        if File::create_new(&probe).is_err() {
            write(&link, "fov:1.0\n").unwrap_err();
            assert_eq!(fs::read_to_string(&file).unwrap(), "fov:0.75\n");
        }
        fs::set_permissions(&shared, Permissions::from_mode(0o700)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_save_preserves_shared_files_and_unrelated_links() {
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
        write(&file, "fov:1.0\n").unwrap_err();
        assert_eq!(fs::read_to_string(&second).unwrap(), "fov:0.75\n");
        assert_eq!(fs::metadata(&file).unwrap().nlink(), 2);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(all(test, windows))]
#[test]
fn an_open_file_that_denies_replacement_keeps_its_contents() {
    use std::os::windows::fs::OpenOptionsExt;
    let path = std::env::temp_dir().join(format!("horizon-deny-delete-{}", std::process::id()));
    fs::write(&path, "old").unwrap();
    // FILE_SHARE_READ | FILE_SHARE_WRITE, without FILE_SHARE_DELETE.
    let open = File::options()
        .read(true)
        .share_mode(3)
        .open(&path)
        .unwrap();
    write(&path, "new").unwrap_err();
    assert_eq!(fs::read_to_string(&path).unwrap(), "old");
    drop(open);
    write(&path, "new").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new");
    fs::remove_file(path).unwrap();
}
