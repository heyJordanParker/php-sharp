# 111. A write is checked as a save that compiles nothing

An agent asks what its text breaks before it writes the file, and has to hear what a save would say, as fast as a save.

## Decision

The compiler has one check, which takes changed files wherever their text comes from. What a write works out is kept apart, in `.sharp/writes/`, where only the next write reads it, because an app runs what the rest of `.sharp/` holds.

## Options

### Chosen: the save's check

Each speed-up of a save is one of a write, and both print the same errors.

### Rejected: a check of its own for an unsaved text

It grew slower than the save's, because most speed-ups of the save passed it by, and it gave other errors.

### Rejected: keeping nothing after a write

The tenth write in a row would ask about all ten again.
