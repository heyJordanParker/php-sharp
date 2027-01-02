//! What `SystemFiles` asks of the disk in a native build.
//!
//! A request is an operation and its fields, answered at once. The answer starts with `+` and the result, is `-` for a
//! file or folder that doesn't exist, or starts with `!` and the reason it failed.

use std::ffi::OsStr;
use std::io::ErrorKind;
use std::io::Read as _;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use crate::system;
use crate::system::OsStrExt as _;
use crate::system::fs;
use crate::system::unix::MetadataExt as _;
use crate::value::List;
use crate::value::Text;

enum Answer {
    Value(Vec<u8>),
    /// A file's bytes after the `+` that every value has before it, so they are read to where they stay.
    File(Vec<u8>),
    Missing,
}

/// The answer to a request of `SystemFiles`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_files_call(operation: ManuallyDrop<Text>, fields: ManuallyDrop<List<Text>>) -> Text {
    let answer = match call(&operation, &fields) {
        Ok(Answer::Value(result)) => [b"+".as_slice(), &result].concat(),
        Ok(Answer::File(result)) => result,
        Ok(Answer::Missing) => b"-".to_vec(),
        Err(reason) => format!("!{reason}").into_bytes(),
    };

    Text::new(answer)
}

fn call(operation: &[u8], fields: &[Text]) -> Result<Answer, String> {
    let (path, second) = match fields {
        [path] => (path, None),
        [path, second] => (path, Some(&**second)),
        _ => return Err("a request of no path".to_owned()),
    };
    let path = text(path);
    let second = || second.ok_or("a request without its second field");
    let value =
        |result: std::io::Result<()>| result.map(|()| Answer::Value(Vec::new())).map_err(|error| error.to_string());
    let flag = |yes: bool| Answer::Value(if yes { b"1".to_vec() } else { b"0".to_vec() });

    match operation {
        b"read" => match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                let mut result = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0) + 2);
                result.push(b'+');
                #[cfg_attr(
                    not(target_arch = "wasm32"),
                    expect(clippy::verbose_file_reads, reason = "the bytes go after what is there")
                )]
                let read = fs::File::open(&path).and_then(|mut file| file.read_to_end(&mut result));

                read.map(|_| Answer::File(result)).map_err(|error| error.to_string())
            }
            _ => Ok(Answer::Missing),
        },
        b"write" | b"append" => {
            let contents = second()?;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(operation == b"append")
                .truncate(operation == b"write")
                .open(&path)
                .map_err(|error| error.to_string())?;

            value(file.write_all(contents))
        }
        b"exists" => Ok(flag(is_file(&path))),
        b"isDirectory" => Ok(flag(is_folder(&path))),
        b"delete" => {
            if is_file(&path) {
                return value(fs::remove_file(&path));
            }

            Ok(Answer::Value(Vec::new()))
        }
        b"copy" => {
            let to = text(second()?);

            fs::copy(&path, &to).map(|_| Answer::Value(Vec::new())).map_err(|error| error.to_string())
        }
        b"move" => {
            let to = text(second()?);
            match fs::rename(&path, &to) {
                Err(error) if error.kind() == ErrorKind::CrossesDevices => {
                    fs::copy(&path, &to).map_err(|error| error.to_string())?;

                    value(fs::remove_file(&path))
                }
                result => value(result),
            }
        }
        b"list" => {
            if !is_folder(&path) {
                return Ok(Answer::Missing);
            }
            let mut names: Vec<Vec<u8>> = fs::read_dir(&path)
                .map_err(|error| error.to_string())?
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().into_encoded_bytes())
                .collect();
            names.sort();
            let mut out = Vec::new();
            for name in names {
                let _ = write!(out, "{}:", name.len());
                out.extend_from_slice(&name);
            }

            Ok(Answer::Value(out))
        }
        b"createDirectory" => {
            if is_folder(&path) {
                return Ok(Answer::Value(Vec::new()));
            }

            value(fs::create_dir_all(&path))
        }
        b"deleteDirectory" => value(fs::remove_dir(&path)),
        b"size" => match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => Ok(Answer::Value(metadata.len().to_string().into_bytes())),
            _ => Ok(Answer::Missing),
        },
        b"lastModified" => match fs::metadata(&path) {
            Ok(metadata) => Ok(Answer::Value(metadata.mtime().max(0).to_string().into_bytes())),
            Err(_) => Ok(Answer::Missing),
        },
        b"temporaryFile" => temporary_file(&path),
        _ => Err(format!("the files driver has no operation {}", String::from_utf8_lossy(operation))),
    }
}

fn is_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}

fn is_folder(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|metadata| metadata.is_dir())
}

/// A path as the program gave it, byte for byte.
fn text(bytes: &[u8]) -> PathBuf {
    PathBuf::from(OsStr::from_bytes(bytes))
}

/// A new, empty file in the folder `directory`, named `sharp` and six more characters.
fn temporary_file(directory: &Path) -> Result<Answer, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seed = system::seed();
    for _ in 0..100 {
        let mut number = seed.wrapping_add(NEXT.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed));
        let mut name = String::from("sharp");
        for _ in 0..6 {
            let digit = (number % 36) as u8;
            name.push(char::from(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 }));
            number /= 36;
        }
        match fs::OpenOptions::new().write(true).create_new(true).open(directory.join(&name)) {
            Ok(_) => return Ok(Answer::Value(directory.join(name).into_os_string().into_encoded_bytes())),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }

    Err("no free name".to_owned())
}
