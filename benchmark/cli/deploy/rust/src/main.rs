use std::fs;
use std::path::Path;
use std::process::Command;
use std::process::ExitCode;
use std::time::Instant;

use regex::Regex;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

#[derive(Deserialize)]
struct Config {
    name: String,
    hosts: Vec<String>,
    #[serde(default = "three")]
    retries: i64,
}

fn three() -> i64 {
    3
}

#[derive(Serialize)]
struct Entry {
    name: String,
    extension: String,
    sha256: String,
}

#[derive(Serialize)]
struct Manifest {
    version: String,
    entries: Vec<Entry>,
}

fn check(path: &str) -> ExitCode {
    let Ok(text) = fs::read_to_string(path) else {
        println!("{path} is missing");
        return ExitCode::FAILURE;
    };
    match toml::from_str::<Config>(&text) {
        Ok(read) => {
            println!(
                "{} goes to {} with {} retries",
                read.name,
                read.hosts.join(", "),
                read.retries
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn manifest(folder: &str) -> ExitCode {
    let mut names: Vec<String> = fs::read_dir(folder)
        .map(|read| {
            read.flatten()
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut entries = Vec::new();
    for name in names {
        let path = format!("{folder}/{name}");
        if Path::new(&path).is_dir() {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let extension = Path::new(&name)
            .extension()
            .map(|text| text.to_string_lossy().into_owned())
            .unwrap_or_default();
        let sha256 = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        entries.push(Entry {
            name,
            extension,
            sha256,
        });
    }
    let manifest = Manifest {
        version: "v1".to_owned(),
        entries,
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&manifest).unwrap_or_default()
    );
    ExitCode::SUCCESS
}

fn log(path: &str) -> ExitCode {
    let Ok(pattern) = Regex::new(r"^\[(\w+)\] (.*)$") else {
        return ExitCode::FAILURE;
    };
    let mut levels: Vec<(String, i64)> = Vec::new();
    for line in fs::read_to_string(path).unwrap_or_default().lines() {
        if let Some(found) = pattern.captures(line) {
            match levels.iter_mut().find(|(level, _)| *level == found[1]) {
                Some((_, count)) => *count += 1,
                None => levels.push((found[1].to_owned(), 1)),
            }
        }
    }
    for (level, count) in levels {
        println!("{level:<8} {count}");
    }
    ExitCode::SUCCESS
}

fn run(command: &[String]) -> ExitCode {
    let start = Instant::now();
    let program = command.first().map_or("true", String::as_str);
    let Ok(result) = Command::new(program)
        .args(command.get(1..).unwrap_or_default())
        .output()
    else {
        return ExitCode::FAILURE;
    };
    print!("{}", String::from_utf8_lossy(&result.stdout));
    let took = start.elapsed().as_nanos() > 0;
    println!("{}, took time: {took}", result.status.code().unwrap_or(-1));
    if result.status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn one(words: &[String]) -> ExitCode {
    let word = |at: usize, other: &str| words.get(at).cloned().unwrap_or_else(|| other.to_owned());
    match word(1, "help").as_str() {
        "check" => check(&word(2, "deploy.toml")),
        "manifest" => manifest(&word(2, ".")),
        "log" => log(&word(2, "deploy.log")),
        "run" => run(words.get(2..).unwrap_or_default()),
        _ => {
            println!("deploy check|manifest|log|run");
            ExitCode::SUCCESS
        }
    }
}

fn all() -> ExitCode {
    let folder = std::env::temp_dir().join(format!("deploy-{}", std::process::id()));
    let folder = folder.to_string_lossy().into_owned();
    let (config, log) = (
        format!("{folder}/deploy.toml"),
        format!("{folder}/deploy.log"),
    );
    let _ = fs::create_dir(&folder);
    let _ = fs::write(
        &config,
        "name = \"shop\"\nhosts = [\"a.example\", \"b.example\"]\nretries = 5\n",
    );
    let _ = fs::write(
        &log,
        "[info] start\n[warn] slow\n[info] done\nno line of the log\n",
    );
    let given =
        |words: &[&str]| -> Vec<String> { words.iter().map(|word| (*word).to_owned()).collect() };
    one(&given(&["deploy", "check", &config]));
    one(&given(&["deploy", "manifest", &folder]));
    one(&given(&["deploy", "log", &log]));
    one(&given(&["deploy", "run", "echo", "deployed"]));
    let _ = fs::remove_file(&config);
    let _ = fs::remove_file(&log);
    let _ = fs::remove_dir(&folder);
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().collect();
    if words.len() < 2 { all() } else { one(&words) }
}
