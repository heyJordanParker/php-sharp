# A save that fills opcache is served within two seconds: Breadboard

| Place | Affordance | Wires out |
|---|---|---|
| php-http main | `first_process(listen)` | the first process, or on to the engine in a worker |
| first process | `supervise` loop | `start_worker`, SIGUSR1 to older workers, SIGTERM on a stop |
| first process | the alive pipe's write end | closes when the first process ends |
| worker | `follow_builds`, then `switch` | `move_from_full_cache` |
| worker | `move_to_successor` | SIGUSR2 to the first process |
| worker | the alive reader thread | SIGTERM to itself at end of file |
| worker | `tell_ready` | the first process's ready read |
