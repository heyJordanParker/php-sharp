# Runtime image splits build toolchain and tracks Debian security feed

## Request

Unblock every `IMAGE` CI run and `master` from the 60 Trivy CVEs in `linux-libc-dev`, and fix the core runtime image architecture so unused build packages never ship in production and future runtime-library security fixes are picked up automatically.

## Related requests

- Container image publishing (`sharp publish` / release runtime images) and Trivy vulnerability scanning in `.github/workflows/image.yml`.

## Problem

Both `IMAGE (linux/amd64)` and `IMAGE (linux/arm64)` fail Trivy with 60 findings (59 high, 1 critical) in `linux-libc-dev 6.12.122-1` (fixed in `6.12.123-1`). Two architectural flaws cause this:

1. `sharp/docker/runtime/runtime.Dockerfile` installs `$PHPIZE_DEPS` (`gcc`, `g++`, `make`, `autoconf`, `dpkg-dev`, `re2c`, `libc-dev` which pulls `linux-libc-dev`) and `bison` into `base`, and `runner` inherits from `base` via `fixed`, even though `install` strips `phpize`, `php-config`, `pecl`, and `install-php-extensions` out of `runner`.
2. `.github/workflows/image.yml` fingerprints `php-sharp-base:$fingerprint` using only `runtime.Dockerfile`, `PHP_VERSION`, and `PLATFORM`, ignoring the Debian archive `apt-get upgrade` actually reads, so cached base images stay frozen on old package versions until someone edits `runtime.Dockerfile`.

## Why

Production runtime images should never contain a C compiler toolchain or kernel headers, and content-addressed base caches must include every upstream input they read (`trixie/InRelease` and `trixie-security/InRelease`) so security updates flow automatically with zero manual bumps.

## Goal

Smaller, minimal runtime images with zero C build toolchain (`gcc`, `g++`, `make`, `bison`, `libc-dev`, `linux-libc-dev`) and an automatic content-addressed cache that rebuilds the day Debian publishes a security fix for any shipped runtime library.

## Current state

`sharp/docker/runtime/runtime.Dockerfile` has a single `base` stage carrying both `$PHPIZE_DEPS` + `bison` and runtime shared libraries. `.github/workflows/image.yml` caches `php-sharp-base:$fingerprint` keyed only on `runtime.Dockerfile`, `PHP_VERSION`, and `PLATFORM`.

## Root cause

Build-time dependencies (`$PHPIZE_DEPS`, `bison`) were placed in the shared `base` stage instead of a separate build stage, and the Debian archive index files (`InRelease`) were omitted from the `base` cache fingerprint.

## Solution

Update `sharp/docker/runtime/runtime.Dockerfile` and `.github/workflows/image.yml`:

1. **Split `base` into `runtime-base` and `build-base` in `sharp/docker/runtime/runtime.Dockerfile`:**
   - `runtime-base` (`FROM ${BASE_IMAGE}`): installs only runtime shared libraries (`ca-certificates`, `libedit2`, `libicu76`, `libsodium23`, `libxml2`, `libavif16`, `libpq5`, `libxpm4`, and the runtime libraries of `imagick`/`gd`/`pgsql`) with `apt-get upgrade -y --no-install-recommends`. Contains no `gcc`, `g++`, `make`, `autoconf`, `dpkg-dev`, `re2c`, `bison`, `libc-dev`, or `linux-libc-dev`.
   - `fixed`, `runner`, and `dev` inherit from `runtime-base`.
   - `build-base` (`FROM runtime-base`): adds `$PHPIZE_DEPS`, `bison`, `curl`, and `xz-utils` exclusively for `source`, `engine`, `php-build`, and `extension-build` (all discarded before `runner` and `dev`).
2. **Include Debian `InRelease` digests in `runtime-base`'s cache fingerprint in `.github/workflows/image.yml`:**
   - Fetch `trixie/InRelease` and `trixie-security/InRelease` from the Debian archive `apt` reads (using `sharp/bin/network`), and include their hashes alongside `runtime.Dockerfile`, `PHP_VERSION`, and `PLATFORM` in `php-sharp-base:$fingerprint` (targeting `--target runtime-base`).
   - Pass `--build-context runtime-base=docker-image://$image` to the downstream build. Quiet days hit cache in 0 seconds; days with a Debian security update rebuild `runtime-base` automatically (~25 seconds without `gcc`/`bison`).

## Ways

- **CURRENT (single `base` with `$PHPIZE_DEPS`, no `InRelease` in hash):** Ships `gcc` and `linux-libc-dev` in production and freezes stale packages until `runtime.Dockerfile` is edited. Rejected.
- **Add `InRelease` to hash without splitting `base`:** Unblocks today's scan, but keeps shipping `gcc` and `linux-libc-dev` in production runtime images so every future kernel-header CVE triggers rebuilds and inflates image size. Rejected.
- **Split `runtime-base` / `build-base` + include `InRelease` in `runtime-base` fingerprint (picked):** Permanently removes `linux-libc-dev` and the C compiler toolchain from shipped runtime images AND automatically refreshes runtime libraries when Debian ships a security fix.

## User's perspective

Developers get smaller, cleaner runtime container images with no C compiler toolchain, and builders never get blocked on stale Debian CVE scans.

## UX

```text
$ docker run --rm ghcr.io/heyjordanparker/php-sharp:<version> dpkg-query -W linux-libc-dev gcc
dpkg-query: no packages found matching linux-libc-dev
dpkg-query: no packages found matching gcc
```

## Architecture

Multi-stage OCI image separation in `sharp/docker/runtime/runtime.Dockerfile` (`runtime-base` -> `fixed` -> `runner` / `dev`; `runtime-base` -> `build-base` -> `source` / `engine` / `php-build` / `extension-build`), with content-addressed `runtime-base` caching in `.github/workflows/image.yml` keyed on `(runtime.Dockerfile, PHP_VERSION, PLATFORM, trixie/InRelease, trixie-security/InRelease)`.

## sharp/docker, `sharp/docker/runtime`

### Capabilities

```diff
  - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
+ - Shipped PHP# runtime container images exclude C build toolchains (`gcc`, `linux-libc-dev`) and automatically pick up Debian security updates when cached.
```

### Precedent

```diff
+ - Multi-stage runtime/builder image split (Distroless / official slim runtime images) with content-addressed upstream security feed key.
```

### API

```diff
  - ghcr.io/heyjordanparker/php-sharp:<version>
  - ghcr.io/heyjordanparker/php-sharp:<version>-dev
  - .github/workflows/image.yml
```

### Depends on

Existing Debian `trixie-slim` base image mirror, `sharp/bin/network`, and Trivy scan step in `.github/workflows/image.yml`.

## Related work

Unblocks all pending land runs and `master` `IMAGE` jobs.

## Overlaps

Owned by `sharp/docker/runtime/runtime.Dockerfile` and `.github/workflows/image.yml`.

## Verification

1. Failing-first checks:
   - Assert the built `runner` image contains neither `linux-libc-dev` nor `gcc` (fails today).
   - Assert the `runtime-base` fingerprint function changes when either `trixie/InRelease` or `trixie-security/InRelease` changes (fails today).
2. Both `IMAGE (linux/amd64)` and `IMAGE (linux/arm64)` pass Trivy (0 fixable critical/high CVEs) and all existing extension smoke tests on CI.

## Done when

1. `runtime.Dockerfile` splits `runtime-base` from `build-base` and `runner`/`dev` contain no `linux-libc-dev` or `gcc`.
2. `image.yml` includes `trixie/InRelease` and `trixie-security/InRelease` in the `runtime-base` fingerprint.
3. Both `IMAGE` jobs pass on `master`.

## Revisions

- 1: First revision.
