+++
title = "Installation"
description = "Install Mago via the shell installer, a manual download, Composer, or a Nix flake."
nav_order = 20
nav_section = "Guide"
+++
# Installation

Mago ships as a single static binary. Pick whichever installation route suits your environment.

## Shell installer (macOS, Linux)

The recommended path on macOS and Linux. The script detects your platform, fetches the matching release archive, and drops the binary into your PATH.

With `curl`:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash
```

With `wget`:

```sh
wget -qO- https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash
```

### Pin a specific version

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash -s -- --version=1.2.3
```

The same syntax works with `wget`.

### Verify the download

The installer checks the archive against the SHA-256 in the release's `mago-<version>-sha256sums.txt` before unpacking it. No flag required, and no `gh`.

To make that check a stated requirement of your script, pass `--always-verify`. The installer aborts before touching your PATH if neither `sha256sum` nor `shasum` is installed, or the SHA-256 does not match.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://raw.githubusercontent.com/heyJordanParker/php-sharp/master/sharp/mago/scripts/install.sh | bash -s -- --always-verify
```

To opt out entirely, pass `--no-verify`. The two flags are mutually exclusive.

## Manual download

The recommended path on Windows and a fine fallback on any system without `bash`.

1. Open the [releases page](https://github.com/heyJordanParker/php-sharp/releases).
2. Download the archive for your operating system. The naming follows `mago-<version>-<target>.tar.gz`.
3. Extract the archive and place the binary somewhere on your PATH.

If you keep the archive around, you can verify it yourself before extracting.

```sh
VERSION=1.2.3
TARGET=x86_64-unknown-linux-gnu  # adjust for your platform
ASSET=mago-${VERSION}-${TARGET}.tar.gz

gh release download "v$VERSION" --repo heyJordanParker/php-sharp --pattern "$ASSET" --pattern "mago-${VERSION}-sha256sums.txt"
grep " $ASSET\$" "mago-${VERSION}-sha256sums.txt" | sha256sum --check

tar -xzf "$ASSET"
sudo mv "mago-${VERSION}-${TARGET}/mago" /usr/local/bin/
```

A successful check prints the archive's name and `OK`.

The SHA-256 is of the archive, not of the extracted binary. If you only kept the binary you cannot verify it directly. Re-download the archive, check it, and compare the inner binary's `sha256sum` to the one already on your system.

## Package managers

### Composer

For PHP projects:

```sh
composer require --dev "heyjordanparker/mago-sharp:^0.8"
```

A project with `.sharp` files runs `mago compile` when it deploys, and `composer install --no-dev` installs no `require-dev` package. So such a project requires the package without `--dev`, or its release has no `vendor/bin/mago`.

The Composer package is a thin wrapper. The first call to `vendor/bin/mago` downloads the matching pre-built binary from the GitHub release and caches it. Subsequent calls reuse the cache and make no network requests. Each package version ships the SHA-256 of every archive its release built, and the wrapper refuses to unpack a download whose SHA-256 differs, so the version you require pins the exact binary.

If GitHub's anonymous rate limit blocks the first download (common on shared CI runners) set `GITHUB_TOKEN` or `GH_TOKEN` for that one invocation. In GitHub Actions the token is not exported automatically, so pass it explicitly:

```yaml
- run: vendor/bin/mago lint
  env:
    GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```

### Nix Flake

You can run and build Mago yourself via [Nix flakes](https://nixos.wiki/wiki/flakes):

```sh
nix run 'git+https://github.com/heyJordanParker/php-sharp?dir=sharp/mago' -- --version
```

Note: the Mago main repository relies on `.gitattributes` for distribution, so you have to use `git+https`
in order to get all the files necessary for Mago to compile.

## Verifying releases in detail

Every release publishes `mago-<version>-sha256sums.txt`, the SHA-256 of every archive the release built (per-platform tarball, source tarball, and source zip). The release's own run checks each archive against it before it publishes, and the installer and `mago self-update` check the archive they download against it before they extract anything.

The shell installer chooses one of two modes based on the flags you pass.

| Mode | Flag | Behaviour |
| :--- | :--- | :--- |
| `auto` | none | Verifies the release's SHA-256 checksum. |
| `always` | `--always-verify` | The same check, stated as a requirement: a missing `sha256sum` and `shasum`, or a failed match, aborts the install. |
| `never` | `--no-verify` | Skips the check. |

If the check fails, the script copies the unverified archive to your current working directory as `<file>.unverified.tar.gz` (so it survives the temp-dir cleanup and you can inspect it forensically), prints a red error, and exits before extraction. Nothing reaches your PATH.

### Pinning the install script

The installer URL above serves [`sharp/mago/scripts/install.sh`](https://github.com/heyJordanParker/php-sharp/blob/master/sharp/mago/scripts/install.sh) from the `master` branch. Future revisions are picked up automatically, which is convenient but also means future installer changes land without warning.

For stricter supply-chain hygiene, pin the script to a specific commit you have reviewed:

```sh
COMMIT=cd4cf4dfdbc72bd028ad26d11bcc815a49e27e9a  # replace with a commit you have read
curl --proto '=https' --tlsv1.2 -sSf \
  "https://raw.githubusercontent.com/heyJordanParker/php-sharp/${COMMIT}/sharp/mago/scripts/install.sh" \
  | bash -s -- --always-verify
```

GitHub does not rewrite files at a given SHA, so the bytes you reviewed are the bytes you run. Updating the pin is a deliberate act: read the new commit, then bump `COMMIT`.

## Verify the install

```sh
mago --version
```

If that prints a version, you are ready to [run Mago against your code](/guide/getting-started/).
