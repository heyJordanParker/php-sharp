# How the watch finds each save, and what it measured

The measured tables and the parts of [design.md](design.md). Every run: the test host's container on a Mac folder, 2,000 files, a test that returns a string for `int`, `sharp test --watch` built in debug.

## Master's poll

The time from the save to the error, seconds, three saves each:

```text
events off, in place   4.31  14.72  11.55
events off, rename    10.09  11.53  11.47
events on,  in place   1.92   2.18   2.01
events on,  rename     2.47  11.51   7.76
```

The interval is `max(1 s, 100 x the last comparison)`. A comparison of 2,000 files takes 85 ms of processor time and about 244 ms cold, so it is 8.5 to 24 s. With events on, a save in place got its event after 0.3 to 1 s, and of six rename saves one got an event.

## What a poll costs

A bare pass over the 2,000 files (inode, size, mtime) costs 20 to 43 ms of processor time. Every 250 ms is 5.2 s of processor time a minute, every second 2.6, every 5 s 0.5, so idle under 0.3 needs 8 s or more. A guest that polls every 20 ms with events off saw a save in place after 0.04 to 0.16 s, and a rename save's folder after 0.17 to 0.23 s and its file after 0.25 to 0.33 s. A pass over the 9 folders costs 2 to 8 ms cold.

## The prototype

```text
at work      events off                events on
in place     2.03  2.48  1.87 s         1.57  1.67  1.93 s
rename       2.32  1.61  2.44 s         1.63  1.59  1.57 s
```

- "changed." appeared 0.18 to 1.08 s after the save in all twelve. The rest is the round, 1.4 s on the debug build and 0.8 s on CI's, which is not measured.
- Idle two minutes after the last save: 0.35 s a minute with events off, 0.31 with events on. Master's poll is 0.17 to 0.20, so the folder poll costs about 0.14. The debug build is the only one measured.
- First save after idle, events off: in place 2.90 and 3.44 s to "changed.", error at 4.35 and 4.83 s, bound 8.5 s. Events on: 0.36 s and 1.94 s. A rename: 0.15 and 0.75 s to "changed.".

## The parts

- **`Compared::changed(walked, folders_only)`:** with `folders_only` it walks the folders `listed` holds. For a folder whose status changed it reads the names, and the status of each file directly in it (`compare_files_in`). A save in place changes no folder, so only the read of every file finds it.
- **`file_interval(since_save, took)`:** a second while `since_save` is under 2 minutes, else `max(8 s, 100 x took)`, so an idle watch on a larger project stays at a hundredth of one core.
- **`Changes`:** `due` is the next folder read, 250 ms after the last, and `due_files` the next read of every file. `last_save` is the time of the last event or comparison that found a change, and a found change pulls `due_files` to at most a second after it.
- **A folder's modification time moves with the kernel's tick,** about 4 ms. A rename in the tick of an earlier change of its folder leaves the folder's status as it was, and the next read of every file finds it. The tests of the folder read set a folder's time with `File::set_modified`, since a test waits for no clock.

The prototype is one patch of the two files, attached to the thread.
