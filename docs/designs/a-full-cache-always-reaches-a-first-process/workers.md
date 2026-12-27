# A save that fills opcache is served within two seconds: each worker's states

The first process holds each worker's state in `supervise`'s `newest` and `older`, and only it changes a state. The worker writes one thing, its ready byte.

```mermaid
stateDiagram-v2
  [*] --> starting: first process starts it, at the server's start, on a SIGUSR2, or on a new file
  starting --> serving: first process reads its ready byte
  starting --> gone: its app fails to start, and the one before serves on
  starting --> retiring: a newer worker listens before this one did
  serving --> retiring: first process reads a newer worker's ready byte, and sends SIGUSR1
  serving --> retiring: SIGTERM, or its alive pipe closes
  retiring --> gone: its requests finish, or shutdown-timeout cuts them, and first process reaps it
```

- starting: `newest`, holding the read end of its ready pipe.
- serving: `newest`, with that end dropped.
- retiring: in `older`. It takes no build and asks for no move.
- gone: `waitpid` reaped it, and it left `older`.
