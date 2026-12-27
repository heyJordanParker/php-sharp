# What the runtime does

## Start a program

- **Its own streams:** each of the three is a pipe, the starter's own stream, or `/dev/null`. A program that shares one of the starter's streams stays in the starter's process group. `start` makes a new group today, and a program in a new group freezes when it reads the person's terminal.
- **In a terminal, on macOS:** `posix_spawn` with `POSIX_SPAWN_SETSID` and `POSIX_SPAWN_CLOEXEC_DEFAULT`, which opens the new terminal as file 0.
- **In a terminal, on Linux:** `openpty`, `fork`, `login_tty`, `close_range`, `exec`.
- **No other open file** of the starter reaches the program.
- **`exec`:** the terminal is restored, then `execve`.
- **`run` with `Stdio.Inherit`:** the starter ignores `SIGINT` and `SIGQUIT` until the program ended, as `sh` does.

## Wait

Each wait stands in the runtime's loop on kqueue or epoll, so 100 idle terminals work 0 seconds. `ChildProcess` moves to that loop. The runtime waits for each program it started, also when nobody calls `wait`, so none stays in the system's list. The end of a terminal's output is 0 bytes on macOS and `EIO` on Linux, and `null` in PHP#.

## The keeper

`startInTerminal` with `keepAt` runs the app's own executable once more, which turns into the keeper before any code of the app runs. The keeper calls `setsid`, listens at the path with mode 0600, starts the program in a terminal, and is the program's parent.

- **One holder.** The newest `attach` takes over. The older one still reads what came for it, so nothing is lost between the two, also inside one app. Then its `readOutputChunk` gives `null`, and `wait` and each write throw an `IOException`.
- **Nobody reads:** the keeper keeps the newest 1 MiB and drops older output, so the program never stops at a full terminal.
- **Modes:** the keeper notes each mode that the program's output sets or clears: `CSI ? n h` and `l`, and the extended keys of `CSI > n u`. An `attach` gets them first.
- **Questions of the program:** its terminal is ours, so ours answers, as tmux does. That goes for a program without a keeper too. It answers `CSI > q` with PHP#'s name, `CSI ? u` with the extended keys that are on, and `CSI c` with a terminal that has colors. It takes these three out of the output, so no window answers again. Every other question, such as the background color, goes to the app.
- **`attach`:** the keeper sends the modes and what it kept, then `SIGCONT` to the program in front, as `fg` of a shell does, so that program draws its whole screen.
- **The end:** the keeper sends the exit code, removes the path and ends. With no holder it waits for the next one first.
- **`signal`:** to the program that was started, as `SIGTERM` for Claude Code to run its own end steps.
- **`kill`:** `SIGKILL` to every process of the terminal's session.
- **An update of the app:** `attach` tells the keeper its own executable. A keeper that runs another one turns into it with `execve`, with the terminal open. It stays the same process, so it is still the program's parent, and learns its exit code. What it knows goes along in a file it has open.
- **A keeper that is killed:** the runtime of the attached app holds a copy of the terminal, which the keeper sent it with `SCM_RIGHTS`. It starts a new keeper with that copy. The system told the exit code to the killed one alone, so `wait` then throws an `IOException` that says so.
- **Its size:** it starts before the runtime does. A Rust process that listens at a path holds 2 MB.
- **launchd** ends the process group of a service, and the keeper left it with `setsid`.
- **systemd** ends every process of a service when it stops it, unless the unit sets `KillMode=process`. The page of `keepAt` in the spec says so.

## The person's terminal

`tcgetattr` before a `Screen` opens, raw mode while it is open, and the first state back at `dispose`, at `Process.exit`, at `exec`, and when an exception or a signal ends the app. `run` and `start` with the app's own streams give the first state back until that program ended.

## The command line

- `-c 3`, `-c3` and `--count=3` are one. `--` ends the options. A `bool` takes a value only after `=`. A `List` repeats.
- `-h`, `--help`, `--version` and `completions <bash|zsh|fish>` are there in every app. Help shows an enum's values.
- A name with a space, such as `"remote add"`, is a command under a command.
- A struct's parameter whose type is a struct of options adds those options, as clap's `flatten`. One that every command has, such as `--json`, also stands before the command's name: `tool --json list`.
- `root` runs when the line names no command.

## What the person sees

- `write`, `writeLine` and `writeError` drop styles where their stream is no terminal, or `NO_COLOR` is set. `writeBytes` changes nothing.
- A question without a terminal throws an `InvalidOperationException` that holds the question, so a script never hangs.
- Questions and progress go to standard error, as in both crates, so a pipe gets the result alone.
- A key the runtime doesn't know, such as a mouse report, has its bytes and no name.

## What fails

Each is an `IOException` that names it: a program that isn't there, a folder that isn't there, and a path where another program is kept.

## Tried

- A keeper in Python held a real Claude Code on macOS. Its holder was ended with `kill -9`. The second one read the redrawn screen, typed in it, and got exit code 0.
- The same keeper held a shell on macOS and on Linux, in a Debian container. The second holder found the window size the first one had set, and got exit code 7.
- `SIGCONT` made Claude Code draw its whole screen on a Mac. A resize gave 29 of 30 lines.
- A process that held a shell's terminal turned into another executable with `execve`, on macOS and Linux. It read on, and got the shell's exit code 7.
- A second process with a copy of the terminal read and typed on after `kill -9` of the first, on macOS and Linux.
- 100 idle terminals on a Mac woke nothing, and all 100 woke when they printed.
- An app that waits for a program in the person's terminal and doesn't ignore Ctrl+C ended under it.
- With those three answers Claude Code turned its extended keys on, `CSI > 5 u`. Without them it left them off.
- A service of launchd started a keeper with a shell, and was stopped with `launchctl bootout`. The shell went on and answered.

Not tried: Claude Code itself on Linux, and `close_range` in the start there.

## The keeper's checks

- A kept shell outlives `kill -9` of its app. A second app gets the unread output, then the exit code, and the path is gone.
- A second `attach` ends the first one's `readOutputChunk`.
- After `kill -9` of the keeper, the app reads and types on, and the next app attaches.
- An app of a newer build attaches, and no process of the older one is left. The program's exit code still arrives.
- A program that turned on the mouse and its extended keys has them on after an `attach`.
- 100 keepers hold under 250 MB in all.
- 100 kept programs that print nothing work 0 seconds in a minute.
