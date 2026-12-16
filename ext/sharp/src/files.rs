//! The `files` driver: the disk's files and folders, each call on the I/O runtime's blocking pool, so a read or a write
//! never blocks a request thread.
//!
//! A call is one operation line and the operation's `<length>:<bytes>` fields. Its answer starts with `+` and the
//! result, is `-` for a file or folder that doesn't exist, or starts with `!` and the reason it failed.

use std::fs;
use std::io::ErrorKind;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::UNIX_EPOCH;

use crate::driver::field;
use crate::driver::line;

enum Answer {
    Value(Vec<u8>),
    Missing,
}

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let payload = payload.to_vec();
    let answer = tokio::task::spawn_blocking(move || call(&payload))
        .await
        .map_err(|error| error.to_string())?;

    Ok(match answer {
        Ok(Answer::Value(result)) => [b"+".as_slice(), &result].concat(),
        Ok(Answer::Missing) => b"-".to_vec(),
        Err(reason) => format!("!{reason}").into_bytes(),
    })
}

fn call(payload: &[u8]) -> Result<Answer, String> {
    let mut rest = payload;
    let operation = line(&mut rest)?;
    let path = text(field(&mut rest)?);
    let value = |result: std::io::Result<()>| {
        result
            .map(|()| Answer::Value(Vec::new()))
            .map_err(|error| error.to_string())
    };
    let flag = |yes: bool| Answer::Value(if yes { b"1".to_vec() } else { b"0".to_vec() });

    match operation {
        b"read" => match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => fs::read(&path)
                .map(Answer::Value)
                .map_err(|error| error.to_string()),
            _ => Ok(Answer::Missing),
        },
        b"write" | b"append" => {
            let contents = field(&mut rest)?;
            let mut file = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .append(operation == b"append")
                .truncate(operation == b"write")
                .open(&path)
                .map_err(|error| error.to_string())?;
            value(file.write_all(contents))
        }
        b"exists" => Ok(flag(path.is_file())),
        b"isDirectory" => Ok(flag(path.is_dir())),
        b"delete" => {
            if path.is_file() {
                return value(fs::remove_file(&path));
            }
            Ok(Answer::Value(Vec::new()))
        }
        b"copy" => {
            let to = text(field(&mut rest)?);
            fs::copy(&path, &to)
                .map(|_| Answer::Value(Vec::new()))
                .map_err(|error| error.to_string())
        }
        b"move" => {
            let to = text(field(&mut rest)?);
            match fs::rename(&path, &to) {
                Err(error) if error.kind() == ErrorKind::CrossesDevices => {
                    fs::copy(&path, &to).map_err(|error| error.to_string())?;
                    value(fs::remove_file(&path))
                }
                result => value(result),
            }
        }
        b"list" => {
            if !path.is_dir() {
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
            if path.is_dir() {
                return Ok(Answer::Value(Vec::new()));
            }
            value(fs::create_dir_all(&path))
        }
        b"deleteDirectory" => value(fs::remove_dir(&path)),
        b"size" => match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                Ok(Answer::Value(metadata.len().to_string().into_bytes()))
            }
            _ => Ok(Answer::Missing),
        },
        b"lastModified" => match fs::metadata(&path).and_then(|metadata| metadata.modified()) {
            Ok(modified) => Ok(Answer::Value(
                modified
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs())
                    .to_string()
                    .into_bytes(),
            )),
            Err(_) => Ok(Answer::Missing),
        },
        b"temporaryFile" => temporary_file(&path),
        _ => Err(format!(
            "the files driver has no operation {}",
            String::from_utf8_lossy(operation)
        )),
    }
}

/// A path as PHP gave it, byte for byte.
fn text(bytes: &[u8]) -> PathBuf {
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// A new, empty file in the folder `directory`, named `sharp` and six more characters, as PHP's `tempnam` makes one.
fn temporary_file(directory: &Path) -> Result<Answer, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let seed = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64)
        ^ u64::from(std::process::id()) << 32;
    for _ in 0..100 {
        let mut number =
            seed.wrapping_add(NEXT.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed));
        let mut name = String::from("sharp");
        for _ in 0..6 {
            let digit = (number % 36) as u8;
            name.push(char::from(if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            }));
            number /= 36;
        }
        let path = directory.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(_) => return Ok(Answer::Value(path.into_os_string().into_encoded_bytes())),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }

    Err("no free name".to_owned())
}
