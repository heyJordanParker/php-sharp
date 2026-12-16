//! The errors of the store's file operations, each naming its operation and its path, as the `fs-err` crate wraps each
//! `std::fs` call's error: an [`io::Error`] of the failed call's kind, whose inner error is an [`OperationError`].

use std::fmt;
use std::io;
use std::path::Path;
use std::path::PathBuf;

/// What the store did to a path when it failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    CreateFile,
    ReadFile,
    WriteFile,
    RenameFile,
    DeleteFile,
    OpenFolder,
    WalkFolder,
    CreateFolder,
    DeleteFolder,
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CreateFile => "create the file",
            Self::ReadFile => "read the file",
            Self::WriteFile => "write the file",
            Self::RenameFile => "rename the file",
            Self::DeleteFile => "delete the file",
            Self::OpenFolder => "open the folder",
            Self::WalkFolder => "walk the folder",
            Self::CreateFolder => "create the folder",
            Self::DeleteFolder => "delete the folder",
        })
    }
}

/// A failed file operation of the store: what it did, to which path, and the system's error.
#[derive(Debug)]
pub struct OperationError {
    pub operation: Operation,
    pub path: PathBuf,
    pub source: io::Error,
}

impl fmt::Display for OperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "can't {} `{}`: {}", self.operation, self.path.display(), self.source)
    }
}

impl std::error::Error for OperationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.source)
    }
}

/// Wraps the error of `operation` on `path` as an [`OperationError`] of its kind. An error that names its operation
/// already keeps it, so a caller's wrap never hides the store's.
pub fn at(operation: Operation, path: &Path) -> impl FnOnce(io::Error) -> io::Error + '_ {
    move |source| {
        if source.get_ref().is_some_and(|inner| inner.is::<OperationError>()) {
            return source;
        }

        io::Error::new(source.kind(), OperationError { operation, path: path.to_path_buf(), source })
    }
}

/// The operation and path an error of the store names, and the system's error, or `error` itself when it names none.
///
/// # Errors
///
/// Returns `error` when it is no [`OperationError`].
pub fn operation_error(error: io::Error) -> Result<OperationError, io::Error> {
    if error.get_ref().is_none() {
        return Err(error);
    }
    let kind = error.kind();
    let Some(inner) = error.into_inner() else {
        return Err(io::Error::from(kind));
    };

    inner.downcast::<OperationError>().map(|found| *found).map_err(|inner| io::Error::new(kind, inner))
}
