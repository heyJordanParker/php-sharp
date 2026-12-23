# A restore survives a dropped connection

The thread is #th_2laptf2v54kk.

## Problem

`sharp restore` ends on the first download that can't connect. The laws lane hit it once on the published 0.24.112, in a restore of 74 packages (#th_dljnuvv3gz2s-30ahpj):

```text
error: can't reach https://api.github.com/repos/laravel/serializable-closure/zipball/2bfb44e8...:
io: Connection refused.
```

The next run passed. A CI job or a container build has no one to run it again. `Registry::answer` tries a registry's lists twice, with no wait between, and `download` tries an archive once.

## Modules

- `sharp/mago`: no change to its Module.md.
  - Capabilities: "A PHP# developer can install a project's packages".
  - Depends on: no change.

Overlaps: none.

## Capability changes

none

## UX changes

none in what is printed. With no network at all, the error comes up to 7 seconds later than today.

## Precedent

pixi, which PHP#'s packages copy. Its network library, rattler, retries with `ExponentialBackoff` and 3 retries: after 1, 2 and 4 seconds at most, each wait drawn at random up to that. It retries a connection that fails, a timeout, and an answer of 408, 429 or 5xx, and nothing else.

One deviation: an archive that breaks off while it is read is tried again too. pixi streams an archive to disk, and sharp holds it whole before it unpacks it, so the read is part of the try.

## Architecture

```text
sharp/mago/crates/packages/src/source.rs   edit: one `fetched` that sends, reads the body and retries.
                                                 `Registry::answer`'s second try goes, and `download`,
                                                 `json` and `advisories` call it.
```

- **One place asks the network.** Each of the three callers builds its request and hands it over, so no request is left without the retries, and the two copies of the 401, 403 and status checks become one.
- **What is retried** is decided from ureq's error and the status alone. A 401, 403 or 404 fails at once, as does a hash that differs, since asking again changes nothing.
- **The wait** reads `mago_database::clock`, as every wait in sharp does, so a test passes no real time.
- **Git packages** are cloned by `git`, which this doesn't touch.

Rejected: a setting for the number of tries. Nobody asked for one, and pixi's default serves.

## Verification

`cargo test -p mago-packages`, against the tests' own server, on a fake clock:

- an archive whose first two connections are refused or cut off mid-body is installed on the third
- a 503 and a 429 are asked again, and the fourth failure is the error, with the address
- a 404 and a 403 are asked once

## Done when

1. Before the push to `master`, on the `sharp` its CI run built, `sharp restore` of a new web project installs its packages through a proxy that drops the first connection to each address, and exits 0.
2. With no network, it exits 1 within 10 seconds and names an address it can't reach.
3. A `fix:` commit with its changelog.
