# A PHP# build gives no warnings: Frame

## Source

> by default I do NOT want our language to have warnings - we should be strict, make the calls & just leave the correct way no nuance
> but 3rd party code might want to add MORE chekcs on top.

The language owner, 12-17.

A run on PHP# 0.24.154, 12-24: an app has a method named `TextOf` and writes `bill?.note() ?? ""` on a `Bill` that is never null. `sharp build` prints three warnings, `method-name-case`, `redundant-nullsafe-operator` and `redundant-null-coalesce`, and exits 0.

## Problem

An agent builds a PHP# program with a known mistake in it, and the build passes. It leaves the mistake, and the next agent copies it.

## Outcome

- A program that builds holds no mistake the compiler knows of.
- An extension still adds checks of its own, with the levels it chooses.
