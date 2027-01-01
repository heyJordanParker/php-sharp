use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fmt::Write;
use std::fs;
use std::sync::LazyLock;

use chrono::DateTime;
use chrono::SecondsFormat;
use chrono::Utc;
use regex::Regex;

static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^(?<address>\S+) \[(?<time>[^\]]+)\] "(?<method>[A-Z]+) (?<path>\S+) [^"]*" (?<status>\d{3}) (?<size>\d+) (?<took>\d+)ms$"#,
    )
    .unwrap()
});

struct Request {
    address: String,
    time: DateTime<Utc>,
    path: String,
    status: i64,
    size: i64,
    took: i64,
}

impl Request {
    fn read(text: &str) -> Option<Self> {
        let found = LINE.captures(text)?;
        Some(Self {
            address: found["address"].to_owned(),
            time: found["time"].parse().unwrap(),
            path: found["path"].to_owned(),
            status: found["status"].parse().unwrap(),
            size: found["size"].parse().unwrap(),
            took: found["took"].parse().unwrap(),
        })
    }
}

#[derive(Default)]
struct Report {
    hours: HashMap<i64, i64>,
    took: BTreeMap<String, Vec<i64>>,
    addresses: HashSet<String>,
    failed: i64,
    bytes: i64,
    skipped: i64,
}

impl Report {
    fn add(&mut self, request: Option<Request>) {
        let Some(request) = request else {
            self.skipped += 1;
            return;
        };
        *self.hours.entry(request.time.timestamp().div_euclid(3600)).or_default() += 1;
        self.took.entry(request.path).or_default().push(request.took);
        self.addresses.insert(request.address);
        self.bytes += request.size;
        self.failed += i64::from(request.status >= 500);
    }

    fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!(
            "{} addresses, {} bytes, {} failed, {} skipped",
            self.addresses.len(),
            self.bytes,
            self.failed,
            self.skipped
        )];
        for (path, took) in &self.took {
            let mut sorted = took.clone();
            sorted.sort_unstable();
            lines.push(format!(
                "{path:<20} {:>7} {} {}",
                sorted.len(),
                sorted[sorted.len() / 2],
                sorted[sorted.len() * 99 / 100]
            ));
        }
        let mut busiest: Vec<_> = self.hours.iter().collect();
        busiest.sort_by(|one, other| other.1.cmp(one.1).then(one.0.cmp(other.0)));
        lines.extend(busiest.iter().take(3).map(|(hour, count)| format!("{hour} {count}")));
        lines
    }
}

fn written(lines: usize) -> String {
    let paths = ["/", "/orders", "/orders/17", "/login", "/assets/app.css", "/search?q=tea"];
    let methods = ["GET", "GET", "GET", "POST"];
    let mut text = String::new();
    let mut seed = 5i64;
    let mut time = 1767225600;
    for _ in 0..lines {
        seed = seed * 16807 % 2147483647;
        time += seed % 3;
        let status = if seed % 50 == 0 {
            500
        } else if seed % 17 == 0 {
            404
        } else {
            200
        };
        writeln!(
            text,
            "10.0.{}.{} [{}] \"{} {} HTTP/1.1\" {status} {} {}ms",
            seed % 4,
            seed % 250,
            DateTime::from_timestamp(time, 0).unwrap().to_rfc3339_opts(SecondsFormat::Secs, true),
            methods[(seed % 4) as usize],
            paths[(seed % 6) as usize],
            seed % 9000 + 200,
            seed % 1200
        )
        .unwrap();
    }
    text.push_str("not a line of the log\n");
    text
}

fn main() {
    let path = std::env::temp_dir().join(format!("logs-{}", std::process::id()));
    fs::write(&path, written(100000)).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let mut report = Report::default();
    for line in text.lines() {
        report.add(Request::read(line));
    }
    for line in report.lines() {
        println!("{line}");
    }
}
