//! The user a database's programs run as where `sharp` runs as root, as in a container, since PostgreSQL refuses root
//! and MySQL does too.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// The user and group of `nobody` where `sharp` runs as root, and `None` where it runs as anybody else.
#[derive(Clone, Copy, Debug)]
pub struct RunAs(Option<(u32, u32)>);

impl RunAs {
    #[must_use]
    pub fn server() -> Self {
        Self(runs_as_root().then(nobody).flatten())
    }

    /// The program at `path`, run as this user.
    #[must_use]
    pub fn command(self, path: &Path) -> Command {
        let mut command = Command::new(path);
        if let Some((user, group)) = self.0 {
            // The folder `sharp` runs in may be closed to that user.
            command.uid(user).gid(group).current_dir("/");
        }

        command
    }

    /// Makes the file or folder at `path` this user's own.
    ///
    /// # Errors
    ///
    /// When its owner can't be changed.
    pub fn hand_over(self, path: &Path) -> io::Result<()> {
        match self.0 {
            Some((user, group)) => std::os::unix::fs::chown(path, Some(user), Some(group)),
            None => Ok(()),
        }
    }
}

/// Whether this process runs as root.
#[must_use]
pub fn runs_as_root() -> bool {
    // SAFETY: `geteuid` reads this process's own user and no memory of the caller's.
    unsafe { libc::geteuid() == 0 }
}

/// The user and group of `nobody`, which every system has.
fn nobody() -> Option<(u32, u32)> {
    // SAFETY: the name ends in a null byte.
    let record = unsafe { libc::getpwnam(c"nobody".as_ptr()) };
    // SAFETY: the record is null or `getpwnam`'s own, read before any other call of it.
    unsafe { record.as_ref() }.map(|user| (user.pw_uid, user.pw_gid))
}

/// The outermost folder of `path`, itself included, that a user who owns none of them can't enter.
///
/// # Errors
///
/// When a folder of `path` can't be read.
pub fn closed_to_others(path: &Path) -> io::Result<Option<PathBuf>> {
    let path = fs::canonicalize(path)?;
    let mut closed = None;
    for folder in path.ancestors() {
        if fs::metadata(folder)?.permissions().mode() & 0o001 == 0 {
            closed = Some(folder.to_path_buf());
        }
    }

    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_outermost_folder_closed_to_other_users_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(folder.path()).unwrap();
        let home = top.join("home");
        let data = home.join("shop/.data");
        fs::create_dir_all(&data).unwrap();
        for (path, mode) in [(&top, 0o755), (&home, 0o700), (&data, 0o700)] {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }

        // A parent of the temporary folder can be closed too, as `mktemp -d` leaves one, and it is then the outermost.
        let outermost = closed_to_others(&top).unwrap().unwrap_or(home);
        assert_eq!(closed_to_others(&data).unwrap(), Some(outermost), "the outermost closed folder");
    }
}
