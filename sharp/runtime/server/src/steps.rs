//! The steps every request named with `Sharp.Diagnostics`, added up for the one table the server prints when it stops.
//!
//! A request hands over each step as one line of fields apart by `\x1f`: the names of the steps it stands under and its
//! own, apart by `\x1d`, then its cores, the work of all cores, that of the slowest one and the waits, each in
//! nanoseconds, then its limit as the table prints it, empty for none. A line of `by the clock` and why, apart by `\x1f`,
//! is a database server whose time counts by the clock.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The lines of one name under the same steps.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    path: Vec<String>,
    times: u64,
    cores: u64,
    all: u64,
    slowest: u64,
    waits: u64,
    limit: String,
}

static LINES: Mutex<Vec<Line>> = Mutex::new(Vec::new());
static BY_THE_CLOCK: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// What starts the line of a database server counted by the clock.
const CLOCK: &str = "by the clock\x1f";

/// Adds the steps a request ran, as the module's comment writes them.
pub fn record(steps: &[u8]) {
    let mut by_the_clock = BY_THE_CLOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let mut lines = LINES.lock().unwrap_or_else(PoisonError::into_inner);
    for line in String::from_utf8_lossy(steps).lines() {
        match line.strip_prefix(CLOCK) {
            Some(why) => {
                by_the_clock.insert(why.to_owned());
            }
            None => add(&mut lines, line),
        }
    }
}

/// The table of every step recorded, under `name`, or none when no request named a step, and then each server counted
/// by the clock, once.
pub fn table(name: &str) -> Option<String> {
    let mut table = printed(&LINES.lock().unwrap_or_else(PoisonError::into_inner), name)?;
    for why in BY_THE_CLOCK.lock().unwrap_or_else(PoisonError::into_inner).iter() {
        let _ = writeln!(table, "by the clock: {why}");
    }

    Some(table)
}

fn add(lines: &mut Vec<Line>, steps: &str) {
    for step in steps.lines() {
        let mut fields = step.split('\x1f');
        let Some(path) = fields.next() else {
            continue;
        };
        let path: Vec<String> = path.split('\x1d').map(str::to_owned).collect();
        let mut number = || fields.next().and_then(|field| field.parse::<u64>().ok()).unwrap_or(0);
        let (cores, all, slowest, waits) = (number(), number(), number(), number());
        let limit = fields.next().unwrap_or_default().to_owned();
        if let Some(line) = lines.iter_mut().find(|line| line.path == path) {
            line.times += 1;
            line.cores = line.cores.max(cores);
            line.all += all;
            line.slowest += slowest;
            line.waits += waits;
            if !limit.is_empty() && !line.limit.ends_with(", ended") {
                line.limit = limit;
            }
        } else {
            lines.push(Line { path, times: 1, cores, all, slowest, waits, limit });
        }
    }
}

/// The table, as `Sharp.Diagnostics` prints a program's: each column rounded, `time` the two it is made of as they
/// print, and a line of 0 left out. The first line adds up the outermost steps.
fn printed(lines: &[Line], name: &str) -> Option<String> {
    let outermost = lines.iter().filter(|line| line.path.len() == 1);
    let (all, slowest, waits) = outermost
        .fold((0, 0, 0), |(all, slowest, waits), line| (all + line.all, slowest + line.slowest, waits + line.waits));
    let cores = lines.iter().map(|line| line.cores).max()?;
    let tick: u64 = if slowest + waits < 1_000_000_000 { 1_000_000 } else { 100_000_000 };
    let first = format!("{name}, on {cores} {}", if cores == 1 { "core" } else { "cores" });
    let mut rows = vec![(first, all, slowest, waits, String::new())];
    under(lines, &[], &mut rows);
    let width = rows.iter().map(|row| row.0.chars().count()).max().unwrap_or(0) + 3;
    let shown = |ticks: u64| {
        if tick < 100_000_000 { format!("{ticks}ms") } else { format!("{}.{}s", ticks / 10, ticks % 10) }
    };
    let mut table = format!("{:width$}{:>9}{:>15}{:>8}{:>8}\n", "", "all cores", "slowest core", "waits", "time");
    for (index, (row, all, slowest, waits, limit)) in rows.into_iter().enumerate() {
        if index > 0 && all + waits < tick / 2 && limit.is_empty() {
            continue;
        }
        let ticks = |nanoseconds: u64| (nanoseconds + tick / 2) / tick;
        let (all, slowest, waits) = (ticks(all), ticks(slowest), ticks(waits));
        let _ = writeln!(
            table,
            "{row:width$}{:>9}{:>15}{:>8}{:>8}{limit}",
            shown(all),
            shown(slowest),
            shown(waits),
            shown(slowest + waits),
        );
    }

    Some(table)
}

/// Adds a row for each line under `parent`, each followed by its own.
fn under(lines: &[Line], parent: &[String], rows: &mut Vec<(String, u64, u64, u64, String)>) {
    for line in lines {
        let Some((name, above)) = line.path.split_last() else {
            continue;
        };
        if above != parent {
            continue;
        }
        let times = if line.times > 1 { format!(", {} times", line.times) } else { String::new() };
        let row = format!("{}{name}{times}", "  ".repeat(line.path.len()));
        rows.push((row, line.all, line.slowest, line.waits, line.limit.clone()));
        under(lines, &line.path, rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_counted_by_the_clock_is_named_once_under_the_table() {
        record(b"reply\x1f1\x1f0\x1f0\x1f2000000000\x1f\nby the clock\x1fPostgreSQL doesn't tell\n");
        record(b"by the clock\x1fPostgreSQL doesn't tell\n");

        let table = table("shop").expect("a request named a step");

        assert!(table.ends_with("2.0s\nby the clock: PostgreSQL doesn't tell\n"), "{table}");
    }

    #[test]
    fn the_steps_of_two_requests_are_one_table_under_the_project() {
        let mut lines = Vec::new();
        add(&mut lines, "reply\x1f1\x1f1000000000\x1f1000000000\x1f0\x1f\n");
        add(
            &mut lines,
            "reply\x1f1\x1f0\x1f0\x1f2000000000\x1f\nreply\x1dread\x1f1\x1f0\x1f0\x1f2000000000\x1f   of 3.0s\n",
        );

        assert_eq!(
            printed(&lines, "shop").as_deref(),
            Some(concat!(
                "                   all cores   slowest core   waits    time\n",
                "shop, on 1 core         1.0s           1.0s    2.0s    3.0s\n",
                "  reply, 2 times        1.0s           1.0s    2.0s    3.0s\n",
                "    read                0.0s           0.0s    2.0s    2.0s   of 3.0s\n",
            )),
        );
    }
}
