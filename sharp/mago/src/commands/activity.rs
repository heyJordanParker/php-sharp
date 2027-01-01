//! How long a step takes on an idle computer, from its work and its waits, and the table that says it.
//!
//! A step's work is what the processors did for it. Its waits are the time in which nothing of it could run, so time
//! in line for a busy core counts nowhere. `slowest_core` is the work of the busiest of the cores the step is meant
//! for, and `slowest_core` plus `waits` is the step's time.

use std::num::NonZeroU32;
use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;

use crate::commands::activity::processes::Started;

pub(crate) mod processes;

/// The cores `sharp build` and `sharp test` are meant for, what the smallest Mac has.
pub(crate) const CORES: NonZeroU32 = NonZeroU32::MIN.saturating_add(7);

/// The pause before a look at a running step, in milliseconds. Each pause is one of the 21 from this one, so the looks
/// come about 40 times a second and never keep step with what the step does.
const SHORTEST_PAUSE: u64 = 15;

/// The pause before the look of number `looks`.
pub(crate) fn pause(looks: u64) -> Duration {
    Duration::from_millis(SHORTEST_PAUSE + looks * 8 % 21)
}

/// Runs a step that `sharp` does itself on the calling thread and the threads it starts, and counts it. What only the
/// calling thread does adds to the slowest core whole, and the rest is dealt over `cores`, so the count is the same on
/// every computer.
pub(crate) fn of<T>(cores: NonZeroU32, run: impl FnOnce() -> T) -> (T, Counted) {
    let clock = SystemClock;
    let mut started = Started::new();
    let alone = processes::thread_work();
    let (ran, waits, alone, started) = std::thread::scope(|scope| {
        let (done, ended) = mpsc::channel::<()>();
        let watcher = scope.spawn(move || {
            let mut waits = Duration::ZERO;
            let mut at = clock.now();
            let mut looks = 0;
            while clock.recv_timeout(&ended, pause(looks)) == Err(RecvTimeoutError::Timeout) {
                looks += 1;
                let now = clock.now();
                if started.look_with_itself().running == 0 {
                    waits += now.saturating_duration_since(at);
                }
                at = now;
            }

            (waits, started)
        });
        let ran = run();
        let alone = processes::thread_work().saturating_sub(alone);
        drop(done);
        let (waits, started) = watcher.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));

        (ran, waits, alone, started)
    });

    (ran, dealt(cores, started.worked(), alone, waits))
}

/// The count of `all_cores` of work, `alone` of it what only one thread did.
fn dealt(cores: NonZeroU32, all_cores: Duration, alone: Duration, waits: Duration) -> Counted {
    let slowest_core = alone + all_cores.saturating_sub(alone) / cores.get();

    Counted { all_cores: all_cores.max(alone), slowest_core, waits }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Counted {
    pub all_cores: Duration,
    pub slowest_core: Duration,
    pub waits: Duration,
}

impl Counted {
    pub(crate) fn time(&self) -> Duration {
        self.slowest_core + self.waits
    }
}

/// What one look at a running step saw.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Look {
    /// The step's threads that run or stand in line for a core.
    pub running: usize,
    /// The work of the step since it started.
    pub worked: Duration,
}

/// The count of a running step, which each look adds the time since the last one to.
#[derive(Debug)]
pub(crate) struct Count {
    cores: NonZeroU32,
    at: Instant,
    running: usize,
    counted: Counted,
}

impl Count {
    pub(crate) fn new(cores: NonZeroU32, at: Instant) -> Self {
        Self { cores, at, running: 1, counted: Counted::default() }
    }

    /// Counts the work since the last look as shared by the threads that run now, at most one for each core, and the
    /// time since then as a wait when none runs.
    pub(crate) fn look(&mut self, at: Instant, look: Look) {
        let passed = at.saturating_duration_since(self.at);
        let worked = look.worked.saturating_sub(self.counted.all_cores);
        let sharing = if look.running == 0 { self.running } else { look.running };
        let share = u32::try_from(sharing).unwrap_or(u32::MAX).clamp(1, self.cores.get());
        let on_the_slowest = worked / share;
        self.counted.all_cores += worked;
        self.counted.slowest_core += on_the_slowest;
        if look.running == 0 {
            self.counted.waits += passed.saturating_sub(on_the_slowest);
        }
        self.at = at;
        self.running = look.running;
    }

    /// Counts what happened since the last look, once the step ended.
    pub(crate) fn finish(mut self, at: Instant, worked: Duration) -> Counted {
        let running = self.running;
        self.look(at, Look { running, worked });
        self.counted
    }

    pub(crate) fn counted(&self) -> Counted {
        self.counted
    }
}

/// A step of a command, as one line of its table.
#[derive(Debug, Clone)]
pub(crate) struct Step {
    pub name: String,
    pub cores: NonZeroU32,
    pub counted: Counted,
    pub limit: Option<Duration>,
    /// Whether the step was ended at its limit.
    pub ended: bool,
}

/// The table of a command named `name`. None when nothing took any time.
///
/// Its steps ran one after another, unless `longest` gives what the longest chain of steps that waited for each other
/// took: steps beside it ran meanwhile, so the whole takes its slowest core and its waits, and the work of all of them.
pub(crate) fn table(name: &str, steps: &[Step], longest: Option<Counted>) -> Option<String> {
    let mut lines: Vec<(String, u32, Counted, Option<Duration>, bool, usize)> = Vec::new();
    for step in steps {
        match lines.iter_mut().find(|line| line.0 == step.name) {
            Some(line) => {
                line.1 = line.1.max(step.cores.get());
                line.2.all_cores += step.counted.all_cores;
                line.2.slowest_core += step.counted.slowest_core;
                line.2.waits += step.counted.waits;
                line.4 |= step.ended;
                line.5 += 1;
            }
            None => {
                lines.push((step.name.clone(), step.cores.get(), step.counted, step.limit, step.ended, 1));
            }
        }
    }
    let time: Duration = lines.iter().map(|line| line.2.time()).sum();
    let tick = if time < Duration::from_secs(1) { Duration::from_micros(100) } else { Duration::from_millis(100) };
    let ticks = |duration: Duration| (duration.as_nanos() + tick.as_nanos() / 2) / tick.as_nanos();
    let unit = if tick < Duration::from_millis(100) { "ms" } else { "s" };
    let shown = |ticks: u128| format!("{}.{}{unit}", ticks / 10, ticks % 10);
    let cores = lines.iter().map(|line| line.1).max()?;
    let alone = lines.len() == 1 && lines[0].0 == name;
    let mut rows = Vec::new();
    let mut total = [0; 3];
    for (step, _, counted, limit, ended, times) in &lines {
        let columns = [ticks(counted.all_cores), ticks(counted.slowest_core), ticks(counted.waits)];
        if columns == [0; 3] && !*ended {
            continue;
        }
        for (sum, column) in total.iter_mut().zip(columns) {
            *sum += column;
        }
        let step = if *times > 1 { format!("{step}, {times} times") } else { step.clone() };
        let limit = limit.map(|limit| format!("   of {}{}", of_limit(limit), if *ended { ", ended" } else { "" }));
        rows.push((format!("  {step}"), columns, limit.unwrap_or_default()));
    }
    if rows.is_empty() {
        return None;
    }
    if let Some(longest) = longest {
        total[1] = ticks(longest.slowest_core);
        total[2] = ticks(longest.waits);
    }
    let of_one = if alone { rows.remove(0).2 } else { String::new() };
    let unit = if cores == 1 { "core" } else { "cores" };
    rows.insert(0, (format!("{name}, on {cores} {unit}"), total, of_one));
    let width = rows.iter().map(|row| row.0.chars().count()).max().unwrap_or_default() + 3;
    let mut table = format!("{:width$}{:>9}{:>15}{:>8}{:>8}\n", "", "all cores", "slowest core", "waits", "time");
    for (name, [all_cores, slowest_core, waits], limit) in rows {
        let (all_cores, time) = (shown(all_cores), shown(slowest_core + waits));
        let (slowest_core, waits) = (shown(slowest_core), shown(waits));
        table.push_str(&format!("{name:width$}{all_cores:>9}{slowest_core:>15}{waits:>8}{time:>8}{limit}\n"));
    }

    Some(table)
}

/// A limit as the table and the error of a step that reached it say it.
pub(crate) fn of_limit(limit: Duration) -> String {
    if limit < Duration::from_secs(1) {
        format!("{}ms", limit.as_millis())
    } else {
        format!("{:.1}s", limit.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_one_thread_does_stays_whole_and_the_rest_is_dealt_over_the_cores() {
        assert_eq!(dealt(cores(8), ms(5_000), ms(1_000), ms(20)), counted(5_000, 1_500, 20));
        assert_eq!(dealt(cores(8), ms(900), ms(1_000), Duration::ZERO), counted(1_000, 1_000, 0));
    }

    const fn ms(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    const fn us(microseconds: u64) -> Duration {
        Duration::from_micros(microseconds)
    }

    fn cores(cores: u32) -> NonZeroU32 {
        NonZeroU32::new(cores).unwrap()
    }

    fn counted(all_cores: u64, slowest_core: u64, waits: u64) -> Counted {
        Counted { all_cores: ms(all_cores), slowest_core: ms(slowest_core), waits: ms(waits) }
    }

    #[test]
    fn work_counts_by_the_threads_that_run_and_a_wait_only_when_none_does() {
        let start = Instant::now();
        let mut count = Count::new(cores(2), start);

        count.look(start + ms(100), Look { running: 1, worked: ms(40) });
        count.look(start + ms(200), Look { running: 4, worked: ms(240) });
        count.look(start + ms(300), Look { running: 0, worked: ms(240) });
        assert_eq!(count.counted(), counted(240, 140, 100));

        count.look(start + ms(400), Look { running: 0, worked: ms(250) });
        assert_eq!(count.finish(start + ms(450), ms(250)), counted(250, 150, 240));
    }

    #[test]
    fn a_table_adds_up_each_column_and_names_each_limit() {
        let step = |name: &str, cores: u32, counted: Counted, limit: Option<Duration>, ended: bool| Step {
            name: name.to_owned(),
            cores: NonZeroU32::new(cores).unwrap(),
            counted,
            limit,
            ended,
        };
        let steps = [
            step("assets", 8, counted(41_300, 9_600, 2_100), None, false),
            step("rehearse", 8, counted(198_600, 29_300, 700), Some(ms(30_000)), true),
        ];

        assert_eq!(
            table("release", &steps, None).unwrap(),
            concat!(
                "                      all cores   slowest core   waits    time\n",
                "release, on 8 cores      239.9s          38.9s    2.8s   41.7s\n",
                "  assets                  41.3s           9.6s    2.1s   11.7s\n",
                "  rehearse               198.6s          29.3s    0.7s   30.0s   of 30.0s, ended\n",
            )
        );
    }

    #[test]
    fn a_task_of_one_step_is_one_line_in_tenths_of_a_millisecond_under_one_second() {
        let step = Step {
            name: "seed".to_owned(),
            cores: cores(1),
            counted: Counted { all_cores: us(12_340), slowest_core: us(12_340), waits: us(400_060) },
            limit: Some(ms(2_000)),
            ended: false,
        };

        assert_eq!(
            table("seed", std::slice::from_ref(&step), None).unwrap(),
            concat!(
                "                  all cores   slowest core   waits    time\n",
                "seed, on 1 core      12.3ms         12.3ms 400.1ms 412.4ms   of 2.0s\n",
            )
        );
        assert_eq!(table("seed", &[Step { counted: Counted::default(), ..step }], None), None);
    }
}
