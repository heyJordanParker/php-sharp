# 109. PHP# ships the law checker ready to prove

A law is proven on a save, so nothing the checker does may be the same for every project.

## Decision

PHP#'s build saves the checker's loaded library, and `sharp` carries it.

## Options

### Chosen: the saved library

Each start maps one file, which is what Lean's compacted regions are.

### Rejected: a process that stays alive

Every checkout would keep one.

### Rejected: a smaller library

Three fifths of Lean's modules still cost nine tenths of the start.
