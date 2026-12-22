# `sharp publish --container` writes a container image with no Dockerfile and no Docker

## Problem

A PHP# developer who ships an app writes a Dockerfile that runs `sharp restore && sharp publish`, and building its image needs a Docker daemon. The language owner approved `sharp publish --container`, copying `dotnet publish -t:PublishContainer`.

- A developer ships a PHP# app as an image from one command.
- It works on a Mac and in CI, with no Docker installed.
- An image built on a Mac runs. A project published on a Mac stops on Linux with "compiled for a different PHP# engine", since the engine writes code only for its own build.

## Modules

- `sharp/mago`, the `sharp` command: no change to its Module.md.
  - Capabilities: publishing an app.
  - Depends on: the project file `sharp.toml`, ureq, tar, flate2 and sha2.

Overlaps: none.

## Capability changes

```diff
+ - A PHP# developer can publish an app as a container image, with no Dockerfile and no Docker.
+ - A PHP# developer can push that image to a registry with the login Docker already keeps.
+ - A PHP# developer can write that image to a file, or load it into a running Docker or Podman.
+ - A PHP# developer can publish one image for several processor types.
+ - A PHP# developer can set an image's name, tags, base image, ports, variables, labels and user in sharp.toml.
```

## UX changes

```text
$ sharp publish --container
Built shop:latest on ghcr.io/heyjordanparker/php-sharp:0.24.102, linux/arm64.
Loaded it into Docker. Run it with: docker run -p 8080:8080 shop

$ sharp publish --container --registry ghcr.io/acme --tag 1.4.0 --platform linux/amd64,linux/arm64
Pushed ghcr.io/acme/shop:1.4.0 for linux/amd64 and linux/arm64.
linux/amd64 compiles the app when a container starts, since this machine can't write its code.
Publish on linux/amd64 to ship it compiled.
```

```toml
[container]
repository = "shop"              # the project's name
registry = "ghcr.io/acme"        # none: the running Docker or Podman
tags = ["1.4.0", "latest"]       # latest
base-image = "ghcr.io/heyjordanparker/php-sharp:0.24.102"    # this sharp's own release
platforms = ["linux/amd64"]      # this machine's processor, on Linux
ports = [8080]                   # a web app: its [server] port, or 8080. A console app: none
user = 1000                      # the id that runs the app and owns its files. 0, as the base image
env = { APP_ENV = "production" }
labels = { "org.opencontainers.image.source" = "https://github.com/acme/shop" }
```

```text
error: No Docker or Podman runs here. Name a registry with --registry, or a file with --archive shop.tar.
error: ghcr.io refused the push: no login for it. Run `docker login ghcr.io`, or set its credentials in
  ~/.docker/config.json.
error: sharp.toml's [container] has no key `port`. It takes: base-image, env, labels, platforms, ports, ...
```

`sharp new` stops writing a Dockerfile and a .dockerignore, as `dotnet new` writes neither. A project that has one keeps it, and it builds as before. An app that needs an operating system package sets `base-image` to an image of its own.

## Precedent

.NET's `dotnet publish -t:PublishContainer`, copied whole. The keys above are its properties, and their defaults are its defaults.

## Architecture

```text
sharp/mago
├── src/commands/publish.rs            edit: --container, --registry, --tag, --platform, --archive
├── src/container/image.rs             new: the layer, the config, the manifest, the index
├── src/container/registry.rs          new: pull a manifest, log in, upload, over ureq
├── src/container/engine.rs            new: find docker or podman, and load the archive into it
├── crates/database/src/project.rs     edit: [container] joins TABLES
└── templates/                         edit: no Dockerfile, no .dockerignore
```

- **One layer.** A tar of the project under `/app`, with its vendor/ and its published .sharp/, and without .git/ and .env. That is what today's image holds, so public/build and any other ignored output ships. Every file belongs to `user`, as .NET's layer does, and has time 0, so equal files give an equal digest.
- **The start command.** `app/Web.sharp` makes a project a web app, as `sharp run` decides it. Its image starts with `--urls http://0.0.0.0:8080`, as today's web Dockerfile does. With `listen` in sharp.toml's [server], it starts without `--urls`, so that address holds.
- **The base stays in its registry.** Only its manifest and config are read. A push mounts the base's layers into the target repository, or copies them when the registries differ. A load or an archive fetches them once, into the cache.
- **Another platform's code.** The compiler is the engine itself, so it writes code only for its own build. For its own platform, the start command has `--no-build`. For any other it doesn't, so `sharp run` compiles into the app's .sharp/ first, which `user` owns. .NET's image does the same by default: it ships portable code that the runtime compiles as it starts.
- **Login.** Docker's own config.json and its credential helpers, then the registry's Basic or Bearer answer, as .NET reads them.
- ureq, tar, flate2 and sha2 are in the workspace. No crate is added.

Rejected: trees compiled by the engine at start with no analysis. It adds a second compile path to an engine the approved direction deletes.

## Verification

- The layer: `cargo test -p mago container::image` gives one digest for two builds of an unchanged project.
- The push: `sharp publish --container --registry localhost:5000` against a `registry:2` container, then `docker pull` and `docker run` print the app's output.

## Done when

1. On a Mac with Docker off, a `sharp new web` project pushes to a registry, and a Linux machine pulls it and serves the page on the port `docker run -p` maps.
2. The same on Linux, where the container starts with no compile. Both start times are posted.
3. A push to ghcr.io with a login from Docker's config, and one through a credential helper.
4. One image for both processors runs on each.
5. `--archive` and a load into Docker and Podman each run.
6. Two publishes of an unchanged project give one digest. The image holds no .env.
7. A project whose .gitignore names public/build serves a file from it.
8. An image built on a Mac with `user = 1000` starts, compiles and serves. So does one built on Linux.
9. A project with `listen` in [server] answers there, and a console project prints its output and exits.
10. Each refusal prints its text.
