ARG BASE_IMAGE=public.ecr.aws/docker/library/debian:trixie
ARG ALPINE_IMAGE=public.ecr.aws/docker/library/alpine:3.23

# The tools image sharp/docker/tools/Dockerfile builds, which sharp/docker/run builds and tags php-sharp-tools, and
# sharp/docker/publish replaces with --build-context tools=…, the image it builds in the same run.
FROM php-sharp-tools AS tools

FROM ${BASE_IMAGE} AS base

# What every job runs: the test jobs, the build jobs and SPEED. Composer runs on Debian's php-cli, so php-bcmath and
# php-zip give it the ext-bcmath and ext-zip heyjordanparker/php-sharp-composer requires, and php-curl the ext-curl the
# lock of the frozen project requires (#2931). The engine's shared libraries
# are the runtime ones: libicu76, libsqlite3-0, libedit2, libsodium23, libssl3t64, libxml2, liblzma5 and zlib1g. procps
# gives sharp/bin/build-mago's prune pgrep and ps, which find a process running from the build folder. valgrind counts
# what SPEED measures. time is GNU time, which gives sharp/bin/record the peak memory the kernel counted of each command
# it records. zstd packs and extracts the third-party crates' package (#2041). rsync resets benchmark/speed.php's copy
# of the frozen project, which each lane counts in this image (#2114). jq reads the saved run sharp/bin/check workflows
# compares in its step ci_cost_package_builds (#2199). gcc, as cc, and libc6-dev compile and link the C file the
# bridge's unit test checks the generated header with. This layer comes first and changes least, so the test image's
# layers are the Debian base, then this one.
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      ca-certificates \
      composer \
      curl \
      gcc \
      git \
      jq \
      libedit2 \
      libc6-dev \
      libicu76 \
      liblzma5 \
      libsodium23 \
      libsqlite3-0 \
      libssl3t64 \
      libxml2 \
      php-bcmath \
      php-cli \
      php-curl \
      php-xml \
      php-zip \
      procps \
      rsync \
      time \
      unzip \
      valgrind \
      zlib1g \
      zstd \
 && rm -rf /var/lib/apt/lists/*

# The image the Linux test jobs run in: the base layer alone. It has no C++ compiler, no cmake, no library headers, no
# Rust, no Go and no Lean, which only the build jobs run.
FROM base AS test

# What a native program that calls a function ICU answers links: ICU built for musl, which Debian has no package of,
# with its data and the C++ library it needs. Its ICU is the release the engine links.
FROM ${ALPINE_IMAGE} AS intl
RUN apk add --no-cache g++ icu-data-full icu-static \
 && mkdir /intl \
 && cp /usr/lib/libicui18n.a /usr/lib/libicuuc.a /usr/share/icu/*/icudt*.dat /intl/ \
 && cp "$(g++ -print-file-name=libstdc++.a)" "$(g++ -print-libgcc-file-name)" /intl/

# What a native program that calls libcurl links: libcurl and OpenSSL built for musl from the releases and with the
# options sharp/bin/build-mago builds the engine's from, so both answer alike, and Alpine's static zlib.
FROM public.ecr.aws/docker/library/alpine:3.23 AS curl
RUN apk add --no-cache build-base cmake linux-headers perl zlib-dev zlib-static
RUN set -eux; \
	fetch() { wget -q -O "$1" "$2" && echo "$3  $1" | sha256sum -c; }; \
	fetch openssl.tar.gz https://github.com/openssl/openssl/releases/download/openssl-3.6.5/openssl-3.6.5.tar.gz \
		a2157c2830efdec3788939b00c9b0638306d3f0bbb76dc4832ee503bb397df98; \
	fetch curl.tar.xz https://curl.se/download/curl-8.11.1.tar.xz \
		c7ca7db48b0909743eaef34250da02c19bc61d4f1dcedd6603f109409536ab56; \
	mkdir openssl source; \
	tar -xzf openssl.tar.gz -C openssl --strip-components 1; \
	tar -xJf curl.tar.xz -C source --strip-components 1; \
	cd openssl; \
	./Configure --prefix=/curl --openssldir=/etc/ssl --libdir=lib no-shared no-tests no-docs; \
	make -j"$(nproc)"; \
	make install_sw; \
	cd ../source; \
	cmake -S . -B build -DCMAKE_INSTALL_PREFIX=/curl -DCMAKE_INSTALL_LIBDIR=lib -DOPENSSL_ROOT_DIR=/curl \
		-DCURL_CA_BUNDLE=/etc/ssl/certs/ca-certificates.crt -DCURL_CA_PATH=/etc/ssl/certs \
		-DBUILD_SHARED_LIBS=OFF -DBUILD_STATIC_LIBS=ON -DCMAKE_POSITION_INDEPENDENT_CODE=ON -DBUILD_CURL_EXE=OFF \
		-DBUILD_LIBCURL_DOCS=OFF -DBUILD_MISC_DOCS=OFF -DENABLE_CURL_MANUAL=OFF -DBUILD_TESTING=OFF -DBUILD_EXAMPLES=OFF \
		-DCURL_USE_OPENSSL=ON -DCURL_USE_LIBPSL=OFF -DCURL_BROTLI=OFF -DCURL_ZSTD=OFF -DUSE_NGHTTP2=OFF -DUSE_NGTCP2=OFF \
		-DUSE_OPENSSL_QUIC=OFF -DUSE_LIBIDN2=OFF -DCURL_USE_LIBSSH=OFF -DCURL_USE_LIBSSH2=OFF -DUSE_LIBRTMP=OFF \
		-DCURL_USE_GSASL=OFF -DCURL_USE_GSSAPI=OFF -DCURL_DISABLE_LDAP=ON -DCURL_DISABLE_LDAPS=ON; \
	cmake --build build -j"$(nproc)"; \
	cmake --install build; \
	cp /usr/lib/libz.a /curl/lib/; \
	rm -rf /curl/bin /curl/share

# What a native program that opens a SQLite database links: SQLite built for musl from the release and with the options
# sharp/bin/build-mago builds the engine's from, so both answer alike.
FROM public.ecr.aws/docker/library/alpine:3.23 AS sqlite
RUN apk add --no-cache build-base zlib-dev
RUN set -eux; \
	wget -q -O sqlite.tar.gz https://www.sqlite.org/2026/sqlite-autoconf-3540100.tar.gz; \
	echo "926ef8d3eab93fbf6e06011901273eec076b25594a4e1cdadd50c987f4f6d64e  sqlite.tar.gz" | sha3sum -a 256 -c; \
	mkdir source; \
	tar -xzf sqlite.tar.gz -C source --strip-components 1; \
	cd source; \
	CPPFLAGS='-DSQLITE_ENABLE_API_ARMOR=1 -DSQLITE_ENABLE_COLUMN_METADATA=1 -DSQLITE_ENABLE_DBSTAT_VTAB=1 \
		-DSQLITE_ENABLE_FTS3=1 -DSQLITE_ENABLE_FTS3_PARENTHESIS=1 -DSQLITE_ENABLE_FTS5=1 -DSQLITE_ENABLE_GEOPOLY=1 \
		-DSQLITE_ENABLE_JSON1=1 -DSQLITE_ENABLE_MEMORY_MANAGEMENT=1 -DSQLITE_ENABLE_RTREE=1 -DSQLITE_ENABLE_STAT4=1 \
		-DSQLITE_ENABLE_UNLOCK_NOTIFY=1 -DSQLITE_MAX_VARIABLE_NUMBER=250000 -DSQLITE_USE_URI=1' \
		./configure --prefix=/sqlite --disable-shared --enable-static --with-pic --enable-session --disable-readline \
		--disable-editline; \
	make -j"$(nproc)"; \
	make install; \
	rm -rf /sqlite/bin /sqlite/share

# The image the build jobs run in.
FROM base AS build

# autoconf, bison, build-essential, cmake, pkg-config and re2c build the engine. cmake builds the libzip sharp's engine
# links from its archive, and sharp's engine runs readline on libedit and links libxml2's archive, which needs liblzma's.
# The lib*-dev packages are the headers it builds against. actionlint checks each workflow's scripts with shellcheck when
# it finds one. gh publishes each library package sharp/bin/build-mago builds, as BUILD_LINUX's staging runs do (#1568).
# elan and rustup install the toolchains below. linux-perf's perf samples where a run spends its CPU, with the software
# cpu-clock event, since the VM a test host runs Docker in exposes no hardware counter, and strace -f -e futex counts
# where a run's threads wait (#3081). nodejs runs the upload action's retry.js on a fake upload in sharp/bin/check
# workflows, as the runner's Node runs it in a job.
# gcc-aarch64-linux-gnu compiles sharp-runtime's C for arm64, which sharp/bin/link-arm64 links, over the arm64 C headers
# an amd64 image takes from libc6-dev-arm64-cross.
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
      $(if [ "$(uname -m)" = x86_64 ]; then echo libc6-dev-arm64-cross; fi) \
      gcc-aarch64-linux-gnu \
      autoconf \
      bison \
      build-essential \
      cmake \
      elan \
      gh \
      linux-perf \
      nodejs \
      pkg-config \
      re2c \
      rustup \
      shellcheck \
      strace \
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

# The pinned tools: the tools image's PHP-Parser, which sharp/bin/check links where gen_stub.php reads it, its
# actionlint, which sharp/bin/check workflows runs, and its Lean, as elan's toolchain in ELAN_HOME, where sharp finds it,
# and the Rust the repository's rust-toolchain.toml pins, in
# RUSTUP_HOME, which every cargo of the engine and of sharp/bin/build-mago runs. Every user reads and writes ELAN_HOME,
# and reads RUSTUP_HOME, so a container run with sharp/docker/run's --user finds both. A Rust pin that moves without
# this file fails rustup, which can't install the new toolchain into a RUSTUP_HOME the run's user can't write.
ARG RUST_TOOLCHAIN=1.97.1
ENV ELAN_HOME=/opt/elan RUSTUP_HOME=/opt/rustup PATH=/opt/actionlint:$PATH
COPY --from=tools /opt/ /opt/
COPY --from=intl /intl/ /opt/sharp-intl/
COPY --from=curl /curl/ /opt/sharp-curl/
COPY --from=sqlite /sqlite/ /opt/sharp-sqlite/
RUN "$ELAN_HOME"/toolchains/*/bin/lake --version \
 && rustup toolchain install "$RUST_TOOLCHAIN" --profile minimal --component clippy --component rustfmt \
 && rustup target add --toolchain "$RUST_TOOLCHAIN" aarch64-unknown-linux-musl \
 && rustup run "$RUST_TOOLCHAIN" cargo --version \
 && chmod -R a+rX,go-w "$RUSTUP_HOME"

# rustc links aarch64-unknown-linux-gnu through cc and GNU ld.bfd, and x86_64-unknown-linux-gnu through its own rust-lld,
# so the arm64 build links with that lld too, through the toolchain's gcc-ld wrapper: the sharp bin's link took 24.7 s
# with ld.bfd and 2.4 s with lld, medians of 3 rounds (#1612, #1669). Cargo takes a target's rustflags from one source
# only, and the CARGO_TARGET_<triple>_RUSTFLAGS variable comes before every config file's, so a variable here left out the
# rpath sharp/docker/run's config names. Each part of the link is a Cargo config file's instead, which Cargo joins as one
# array: this file for the folder /, which every build under /src reads, and the run's for its target.
RUN if [ "$(uname -m)" = aarch64 ]; then \
      mkdir -p /.cargo \
      && printf '[target.aarch64-unknown-linux-gnu]\nrustflags = ["-Clink-arg=-B%s/toolchains/%s-aarch64-unknown-linux-gnu/lib/rustlib/aarch64-unknown-linux-gnu/bin/gcc-ld", "-Clink-arg=-fuse-ld=lld"]\n' \
        "$RUSTUP_HOME" "$RUST_TOOLCHAIN" > /.cargo/config.toml; \
    fi
