ARG BASE_IMAGE=public.ecr.aws/docker/library/debian:trixie
ARG GOLANG_IMAGE=public.ecr.aws/docker/library/golang:1.27-trixie@sha256:0265811751813d84b20ece57dc7af6c2f9832595c5e8dc3d138f05aca9f9bf28

# The tools image sharp/docker/tools/Dockerfile builds, which sharp/docker/run builds and tags php-sharp-tools, and
# base-images.yml's DEVELOPMENT job replaces with --build-context tools=…, the image it builds in the same job.
FROM php-sharp-tools AS tools

FROM ${GOLANG_IMAGE} AS golang

# The files of the tools image's Lean a law proof reads: the .olean, .olean.private, .olean.server, .ir and .ir.sig
# files of each module the law checker's imports reach, which closure.lean lists from LEAN_IMPORTS, the import lines
# sharp/docker/lean-imports prints. On #1811 that was 9,295 files, 1,477.3 MB, and no law proof read a file outside it.
# A proof runs none of the toolchain's programs, so the test target keeps no other file. lean runs here from the
# toolchain's bin, since the lean on PATH is elan's, which names no default toolchain.
FROM ${BASE_IMAGE} AS lean
ARG LEAN_IMPORTS
COPY --from=tools /opt/elan/ /opt/elan/
COPY closure.lean /tmp/closure.lean
RUN test -n "$LEAN_IMPORTS" \
    && printf '%s\n' "$LEAN_IMPORTS" | sed -n 's/^import //p' | grep -v '^Sharp\.' > /tmp/modules \
    && PATH="$(echo /opt/elan/toolchains/*)/bin:$PATH" lean --run /tmp/closure.lean $(cat /tmp/modules) > /tmp/closure \
    && LC_ALL=C sort /tmp/closure > /tmp/keep \
    && find /opt/elan ! -type d | LC_ALL=C sort | LC_ALL=C comm -23 - /tmp/keep | tr '\n' '\0' | xargs -0 rm -f

FROM ${BASE_IMAGE} AS base

# procps gives sharp/bin/build-mago's prune pgrep and ps, which find a process running from the build folder.
# Composer runs on Debian's php-cli, so php-bcmath and php-zip give it the ext-bcmath and ext-zip
# heyjordanparker/php-sharp-composer requires. cmake builds the libzip mago's engine links from its archive, and mago's
# engine runs readline on libedit and links libxml2's archive, which needs liblzma's. valgrind counts what SPEED
# measures. actionlint checks each workflow's scripts with shellcheck when it finds one. time is GNU time, which gives
# sharp/bin/record the peak memory the kernel counted of each command it records. gh publishes each library package
# sharp/bin/build-mago builds, as BUILD_LINUX's staging runs do (#1568).
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      autoconf \
      bison \
      build-essential \
      ca-certificates \
      cmake \
      composer \
      curl \
      elan \
      gh \
      git \
      php-bcmath \
      php-cli \
      php-xml \
      php-zip \
      pkg-config \
      procps \
      re2c \
      rustup \
      shellcheck \
      time \
      unzip \
      valgrind \
      libargon2-dev \
      libcurl4-openssl-dev \
      libedit-dev \
      libicu-dev \
      liblzma-dev \
      libonig-dev \
      libpq-dev \
      libreadline-dev \
      libsodium-dev \
      libsqlite3-dev \
      libssl-dev \
      libxml2-dev \
      libzip-dev \
      zlib1g-dev \
 && rm -rf /var/lib/apt/lists/*

# The image the Linux test jobs run in: the apt layer and the Lean modules a law proof reads, in ELAN_HOME, where mago
# finds them. It has no Rust and no Go, which only the build jobs run.
FROM base AS test
ENV ELAN_HOME=/opt/elan
COPY --from=lean /opt/elan/ /opt/elan/

# The image the build jobs run in.
FROM base AS build

# The pinned tools: the tools image's PHP-Parser, which sharp/bin/check links where gen_stub.php reads it, its
# actionlint, which sharp/bin/check workflows runs, and its Lean, as elan's toolchain in ELAN_HOME, where mago finds it,
# and the Rust ext/sharp/rust-toolchain.toml pins, in
# RUSTUP_HOME, which every cargo of the engine and of sharp/bin/build-mago runs. Every user reads and writes ELAN_HOME,
# and reads RUSTUP_HOME, so a container run with sharp/docker/run's --user finds both. A Rust pin that moves without
# this file fails rustup, which can't install the new toolchain into a RUSTUP_HOME the run's user can't write.
ARG RUST_TOOLCHAIN=1.97.0
ENV ELAN_HOME=/opt/elan RUSTUP_HOME=/opt/rustup PATH=/opt/actionlint:$PATH
COPY --from=tools /opt/ /opt/
RUN "$ELAN_HOME"/toolchains/*/bin/lake --version \
 && rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal \
 && rustup run "$RUST_TOOLCHAIN" cargo --version \
 && chmod -R a+rX,go-w "$RUSTUP_HOME"

# rustc links aarch64-unknown-linux-gnu through cc and GNU ld.bfd, and x86_64-unknown-linux-gnu through its own rust-lld,
# so the arm64 build links with that lld too, through the toolchain's gcc-ld wrapper: the mago bin's link took 24.7 s
# with ld.bfd and 2.4 s with lld, medians of 3 rounds (#1612, #1669).
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-Clink-arg=-B$RUSTUP_HOME/toolchains/$RUST_TOOLCHAIN-aarch64-unknown-linux-gnu/lib/rustlib/aarch64-unknown-linux-gnu/bin/gcc-ld -Clink-arg=-fuse-ld=lld"

# sharp/bin/hosts, the one place PHP# builds FrankenPHP, builds it with the Go its v1.13.5 release names.
COPY --from=golang /usr/local/go /usr/local/go
ENV PATH=/usr/local/go/bin:$PATH \
    GOTOOLCHAIN=local
