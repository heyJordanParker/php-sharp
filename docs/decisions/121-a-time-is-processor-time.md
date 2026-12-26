# 121. A time is processor time

The clock counts what every other program did meanwhile, so it can't say whether PHP# is slow.

## Decision

A time that PHP# prints or compares is processor time, written in ms and s. A wait stands beside it as a wait.

## Options

### Chosen: processor time

It counts what PHP# itself did, on every thread.

### Rejected: the clock

A busy machine changes its numbers.

### Rejected: a unit named processor seconds

A second is a second.
