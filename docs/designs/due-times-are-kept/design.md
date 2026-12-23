# A job worker works out each schedule's next time once

The thread is #th_qcizr5hcssw7.

## Problem

A project with 24 schedules runs about one job a second, and jobs that were due waited up to 36 minutes. Before each job it takes, `Jobs.loop` works out the whole timetable again. On that project one pass costs 805 ms of processor time on 0.24.46. No release of that project ships until this is fixed.

Source: the project's orchestrator, in the thread.

### Cause

Two causes multiply. `Cron.next` builds every time of up to three days and keeps the first that fits. `Jobs.enqueueDue` calls it for every schedule before every job, with one database query each.

Both runs are on 0.24.148, five calls of `Cron.next` each:

With it back, on `* * * * *`, which has 1,440 times a day: 188 ms.
With it taken away, on `0 0 * * *`, which has one: 0 ms.

## standard library

`sharp/composer/library/Sharp/Jobs`. It has no Module files yet.

### Capabilities

none added, changed or removed. This repairs one: an app runs its scheduled jobs on time.

### Precedent

Hangfire, which `Sharp.Jobs` copies already. It stores each recurring job's next time and looks only at the ones that are due. It finds that time with its library Cronos, which steps to the next minute, hour and day that fit, and never lists the ones between.

### API changes

none. `Cron.next`, `Jobs.schedule` and `Jobs.work` keep their signatures and results.

### Depends on

unchanged.

## Overlaps

none.

## UX changes

none.

## Architecture

1. **One Precedent?** Yes, Hangfire with its own Cronos.
2. **Does it still hold?** Yes, and more closely than today.
3. **From first principles:** a schedule's next time changes only when it was due. So it is worked out then, and once at the start.
4. **Does today's Architecture support that?** Yes. The worker is one long-lived object that already holds the schedules.
5. **One call per action?** Yes, unchanged.

### `Cron.next`

It starts from the time in `after`, and moves each field that doesn't fit to its next number that does, the smaller fields back to their first. It turns only the time it found into an instant. The rules for clock changes stay: a skipped time is due at the change, and a repeated time once or twice as its comment says. The fields are read once, when the `Cron` is created.

### `Jobs`

The worker keeps each schedule's next time in memory. It works them out once at its start, from the last claimed time in `sharp_scheduled`. Before a job it compares the clock with the earliest of them, with no query and no `Cron.next`. A schedule that is due is claimed as today, so several workers still enqueue it once.

A worker that was away for a week enqueues one job for each schedule, for its latest due time, as today.

### Cost

One pass over 24 schedules costs 805 ms of processor time in that project. It becomes one comparison.

## Verification

1. `a_cron_expression_gives_its_next_due_instant.phpt` and `a_scheduled_job_runs_once_at_each_due_time.phpt` pass unchanged.
2. The new `Cron.next` gives the same instant as today's for 10,000 random expressions and starts, in `Europe/Berlin`, `America/New_York`, `Australia/Lord_Howe` and `UTC`, a third of the starts within a day of a clock change.
3. Two workers on one database enqueue each due time once.

## Done when

1. A worker with 24 schedules, two of them `* * * * *`, and 1,000 waiting jobs that do nothing spends under 5 ms of processor time for each job. The same run on 0.24.148 is posted beside it.
2. `new Cron("* * * * *").next(now, utc)` takes under 0.05 ms.
3. Check 2 finds no difference.

## Revisions

1. First version.
