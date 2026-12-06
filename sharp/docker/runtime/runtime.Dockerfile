# No `# syntax=` line: it makes BuildKit pull the docker/dockerfile frontend from Docker Hub with no login (#86), so
# the image builds with BuildKit's own Dockerfile frontend. The WORKFLOWS job of .github/workflows/sharp.yml fails on
# one under sharp/docker.
#
# docker-library/php 8.5/trixie/zts at f6048b5f6e3c2202ee082665a4ccc0d90de291a3, built from this repository's source
# instead of the php.net tarball, then a build stage that compiles php-http, PHP#'s server in sapi/http, against that
# engine, and a runtime stage that runs it. In a container the app listens on plain HTTP on 8080, and a proxy in front
# of it terminates TLS and compresses, as an app's container behind a load balancer does (#1533).
#

# The images are pinned by their digests, and .github/workflows/base-images.yml moves the digests on a branch that an
# issue names, for review. CI sets REGISTRY to ghcr.io/heyjordanparker, where base-images.yml copies the images under
# the same digests.
ARG REGISTRY=public.ecr.aws/docker/library
ARG BASE_IMAGE=${REGISTRY}/debian:trixie-slim@sha256:8aa5a7bf5a1955bddbe7d74fcdd0b91ab30e74362a8b73af672b0481b35b44a0

# The tools image sharp/docker/tools/Dockerfile builds, the one place that pins each file a build would otherwise
# download from github.com, so the image ships the PHP-Parser and the Lean its tests ran with, and builds from the
# sources and scripts its /runtime holds with no download from github.com. A local build tags it php-sharp-tools,
# as sharp/README.md shows, and the IMAGE job of .github/workflows/sharp.yml replaces this stage with
# --build-context tools=…, the image base-images.yml pushes under the blob hash of sharp/docker/tools/Dockerfile.
FROM php-sharp-tools AS tools

FROM ${BASE_IMAGE} AS source

RUN set -eux; \
	apt-get update; \
	apt-get install -y --no-install-recommends \
		autoconf \
		bison \
		make \
		re2c \
		xz-utils \
	; \
	apt-get dist-clean

COPY . /usr/src/php

RUN set -eux; \
	cd /usr/src/php; \
	./buildconf --force; \
	scripts/dev/genfiles; \
	rm -rf autom4te.cache; \
	cd /usr/src; \
	tar -cJf php.tar.xz --owner=0 --group=0 --numeric-owner --sort=name php

FROM ${BASE_IMAGE} AS php-base

# prevent Debian's PHP packages from being installed
# https://github.com/docker-library/php/pull/542
RUN set -eux; \
	{ \
		echo 'Package: php*'; \
		echo 'Pin: release *'; \
		echo 'Pin-Priority: -1'; \
	} > /etc/apt/preferences.d/no-debian-php

# dependencies required for running "phpize"
# (see persistent deps below)
ENV PHPIZE_DEPS \
		autoconf \
		dpkg-dev \
		file \
		g++ \
		gcc \
		libc-dev \
		make \
		pkg-config \
		re2c

# persistent / runtime deps
RUN set -eux; \
	apt-get update; \
	apt-get install -y --no-install-recommends \
		$PHPIZE_DEPS \
		ca-certificates \
		curl \
		xz-utils \
	; \
	# PHP#: remove once the Debian base image ships apt 3.0.4, the CVE-2026-109518 fix.
	apt-get install -y --no-install-recommends --only-upgrade apt libapt-pkg7.0; \
	apt-get dist-clean; \
	# PHP#: apt's and dpkg's logs and ldconfig's cache differ on every build, so the layer kept no digest (#1936).
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache

ENV PHP_INI_DIR /usr/local/etc/php
RUN set -eux; \
	mkdir -p "$PHP_INI_DIR/conf.d"; \
# allow running as an arbitrary user (https://github.com/docker-library/php/issues/743)
	[ ! -d /var/www/html ]; \
	mkdir -p /var/www/html; \
	chown www-data:www-data /var/www/html; \
	chmod 1777 /var/www/html

# Apply stack smash protection to functions using local buffers and alloca()
# Make PHP's main executable position-independent (improves ASLR security mechanism, and has no performance impact on x86_64)
# Enable optimization (-O2)
# Enable linker optimization (this sorts the hash buckets to improve cache locality, and is non-default)
# https://github.com/docker-library/php/issues/272
# -D_LARGEFILE_SOURCE and -D_FILE_OFFSET_BITS=64 (https://www.php.net/manual/en/intro.filesystem.php)
ENV PHP_CFLAGS="-fstack-protector-strong -fpic -fpie -O2 -D_LARGEFILE_SOURCE -D_FILE_OFFSET_BITS=64"
ENV PHP_CPPFLAGS="$PHP_CFLAGS"
ENV PHP_LDFLAGS="-Wl,-O1 -pie"

ENV PHP_VERSION 8.5.13

COPY --from=source /usr/src/php.tar.xz /usr/src/

COPY sharp/docker/runtime/docker-php-source /usr/local/bin/

# PHP#: the release's version, which ext/sharp/Makefile.frag writes into the engine, or else the root package's 0.0.0 in
# sharp/mago/Cargo.toml (#1164).
ARG MAGO_RELEASE
# PHP#: the commit the source is a checkout of, which ext/sharp/Makefile.frag names in the engine's build ID, since the
# source holds no .git (#1230).
ARG SHARP_SOURCE_COMMIT

RUN --mount=type=bind,from=tools,source=/runtime/install-pear-nozlib.phar,target=/tmp/install-pear-nozlib.phar \
	set -eux; \
	\
	savedAptMark="$(apt-mark showmanual)"; \
	apt-get update; \
	apt-get install -y --no-install-recommends \
		git \
		libargon2-dev \
		libcurl4-openssl-dev \
		libicu-dev \
		libonig-dev \
		libreadline-dev \
		libsodium-dev \
		libsqlite3-dev \
		libssl-dev \
		libxml2-dev \
		libzip-dev \
		rustup \
		zlib1g-dev \
	; \
	\
	export \
		CFLAGS="$PHP_CFLAGS" \
		CPPFLAGS="$PHP_CPPFLAGS" \
		LDFLAGS="$PHP_LDFLAGS" \
# https://github.com/php/php-src/blob/d6299206dd828382753453befd1b915491b741c6/configure.ac#L1496-L1511
		PHP_BUILD_PROVIDER='https://github.com/heyJordanParker/php-sharp' \
		PHP_UNAME='Linux - Docker' \
	; \
	docker-php-source extract; \
	cd /usr/src/php; \
	gnuArch="$(dpkg-architecture --query DEB_BUILD_GNU_TYPE)"; \
	debMultiarch="$(dpkg-architecture --query DEB_BUILD_MULTIARCH)"; \
# https://bugs.php.net/bug.php?id=74125
	if [ ! -d /usr/include/curl ]; then \
		ln -sT "/usr/include/$debMultiarch/curl" /usr/local/include/curl; \
	fi; \
	case "$gnuArch" in \
		'i686-linux-'*) \
			# php zend jit assumes SSE registers, xmm0-7, are available (and "Pentium4"/SSE2 is a reasonable baseline)
			# https://github.com/php/php-src/pull/22832
			# so, allow it and use SSE/SSE2 floating-point unit instead of the legacy stack
			export \
				CFLAGS="$CFLAGS -msse2 -mfpmath=sse" \
				CPPFLAGS="$CPPFLAGS -msse2 -mfpmath=sse" \
			; \
			;; \
	esac; \
	test "$PHP_INI_DIR" != "${PHP_INI_DIR%/php}"; \
# PHP#: the options are sharp/docker/runtime/configure-options's, one per line, so $options splits into one word each.
# Its own line, so its failure stops the build. configure and the libtool it writes run under dash, as
# sharp/bin/build-mago's engine does: under bash, libtool's shell around each of the 864 objects took 174.3 of make's
# 499.9 CPU-s outside the compiler (#1801).
	options="$(sharp/docker/runtime/configure-options)"; \
	CONFIG_SHELL=/bin/dash /bin/dash ./configure \
		--build="$gnuArch" \
		--sysconfdir="${PHP_INI_DIR%/php}" \
		--with-config-file-path="$PHP_INI_DIR" \
		--with-config-file-scan-dir="$PHP_INI_DIR/conf.d" \
		$options \
	; \
	make -j "$(nproc)"; \
# PHP#: the PEAR installer is the tools image's, which make install reads from pear/ in place of downloading it from
# pear.php.net, so no outage can stop a release.
	cp /tmp/install-pear-nozlib.phar pear/; \
	make install; \
	find \
		/usr/local \
		-type f \
		-perm '/0111' \
		-exec sh -euxc ' \
			strip --strip-all "$@" || : \
		' -- '{}' + \
	; \
	make clean; \
	\
# https://github.com/docker-library/php/issues/692 (copy default example "php.ini" files somewhere easily discoverable)
	cp -v php.ini-* "$PHP_INI_DIR/"; \
	\
	cd /; \
	docker-php-source delete; \
	rm -rf ~/.cargo ~/.rustup; \
	\
# reset apt-mark's "manual" list so that "purge --auto-remove" will remove all build dependencies
	apt-mark auto '.*' > /dev/null; \
	[ -z "$savedAptMark" ] || apt-mark manual $savedAptMark; \
	find /usr/local -type f -executable -exec ldd '{}' ';' \
		| awk '/=>/ { so = $(NF-1); if (index(so, "/usr/local/") == 1) { next }; gsub("^/(usr/)?", "", so); printf "*%s\n", so }' \
		| sort -u \
		| xargs -rt dpkg-query --search \
# https://manpages.debian.org/trixie/dpkg/dpkg-query.1.en.html#S (we ignore diversions and it'll be really unusual for more than one package to provide any given .so file)
		| awk 'sub(":$", "", $1) { print $1 }' \
		| sort -u \
		| xargs -r apt-mark manual \
	; \
	apt-get purge -y --auto-remove -o APT::AutoRemove::RecommendsImportant=false; \
	apt-get dist-clean; \
	\
# update pecl channel definitions https://github.com/docker-library/php/issues/443
	pecl update-channels; \
	rm -rf /tmp/pear ~/.pearrc; \
	\
# smoke test
	php --version; \
	test "$(php -r 'echo PHP_VERSION;')" = "$PHP_VERSION"; \
	test "$(php -r 'echo PHP_ZTS;')" = 1; \
	php --ri sharp

COPY sharp/docker/runtime/docker-php-ext-* sharp/docker/runtime/zts/docker-php-entrypoint /usr/local/bin/

# sodium was built as a shared module (so that it can be replaced later if so desired), so let's enable it too (https://github.com/docker-library/php/issues/598)
RUN docker-php-ext-enable sodium

ENTRYPOINT ["docker-php-entrypoint"]

# PHP#: the four pinned third-party extensions, built against php-base's engine from the tools stage's sources: igbinary,
# imagick and redis, with igbinary as redis's serializer, for common, and excimer for dev. Each set's folder holds its
# .so and .ini files under files/, laid out as in the image, and in packages the Debian packages its
# install-php-extensions run left installed beyond php-base's, the runtime libraries it links, so install-php-extensions
# stays the one place that knows them. The IMAGE job of .github/workflows/image.yml replaces the extensions stage with
# --build-context extensions=…, the image it pushes under a hash of the extensions' inputs, so a run whose engine
# headers, configure options and Dockerfiles are unchanged builds none of them.
# imagick's `make install` generates its arginfo headers again with the gen_stub.php phpize copies into
# /tmp/pear/temp/imagick/build, which downloads the PHP-Parser it pins when that folder lacks it. So the folder links
# the tools stage's copy of that version first, and pecl deletes the link with its build folder.
FROM php-base AS extension-build

COPY --link --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions

RUN --mount=type=bind,from=tools,source=/runtime/igbinary,target=/usr/src/igbinary,rw \
	--mount=type=bind,from=tools,source=/runtime/imagick,target=/usr/src/imagick,rw \
	--mount=type=bind,from=tools,source=/runtime/phpredis,target=/usr/src/phpredis,rw \
	--mount=type=bind,from=tools,source=/runtime/excimer,target=/usr/src/excimer,rw \
	--mount=type=bind,from=tools,source=/opt,target=/opt/tools \
	set -eux; \
	version=$(sed -n 's/^ *[$]version = "\(.*\)";$/\1/p' /usr/local/lib/php/build/gen_stub.php); \
	if [ ! -d "/opt/tools/PHP-Parser-$version" ]; then \
		echo "The tools image carries no PHP-Parser $version, which build/gen_stub.php pins. Pin it in sharp/docker/tools/Dockerfile." >&2; \
		exit 1; \
	fi; \
	mkdir -p /tmp/pear/temp/imagick/build; \
	ln -s "/opt/tools/PHP-Parser-$version" /tmp/pear/temp/imagick/build/; \
	extension_dir=$(php -r 'echo ini_get("extension_dir");'); \
	installed() { \
		dpkg-query -W -f '${db:Status-Status} ${Package}\n' | awk '$1 == "installed" { print $2 }' | sort; \
	}; \
	build() { \
		group=$1; \
		shift; \
		installed > /tmp/before; \
		install-php-extensions "$@"; \
		mkdir -p "/extensions/$group/files$extension_dir" "/extensions/$group/files$PHP_INI_DIR/conf.d"; \
		installed | comm -13 /tmp/before - > "/extensions/$group/packages"; \
	}; \
	build common /usr/src/igbinary /usr/src/imagick /usr/src/phpredis; \
	for name in igbinary imagick redis; do \
		cp "$extension_dir/$name.so" "/extensions/common/files$extension_dir/"; \
		cp "$PHP_INI_DIR/conf.d/docker-php-ext-$name.ini" "/extensions/common/files$PHP_INI_DIR/conf.d/"; \
	done; \
	build dev /usr/src/excimer; \
	cp "$extension_dir/excimer.so" "/extensions/dev/files$extension_dir/"; \
	cp "$PHP_INI_DIR/conf.d/docker-php-ext-excimer.ini" "/extensions/dev/files$PHP_INI_DIR/conf.d/"; \
	cat /extensions/common/packages /extensions/dev/packages

FROM scratch AS extensions

COPY --from=extension-build /extensions/ /

FROM php-base AS common

WORKDIR /app

RUN apt-get update && \
	# TODO: remove once the php base images ship the CVE-2026-111497 fix
	apt-get -y --no-install-recommends install --only-upgrade libbrotli1 && \
	apt-get clean && \
	# Remove files with non-deterministic content (embedded timestamps and mtimes) to keep image digests reproducible
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache

COPY --link --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions

# PHP#: the extensions beside PHP's own that link outside libraries and that framework images ship, so an app's image
# builds none of them again on each release: the PostgreSQL drivers, gd, imagick, and redis with igbinary as its
# serializer. igbinary, imagick and redis come built from the extensions stage, with the Debian packages they link,
# which this step installs. install-php-extensions builds gd and the PostgreSQL drivers from the engine's own sources,
# keeps each one's runtime libraries and removes its build packages.
COPY --link --from=extensions /common/files/ /
RUN --mount=type=bind,from=extensions,source=/common/packages,target=/tmp/packages \
	apt-get update && \
	xargs --no-run-if-empty apt-get install -y --no-install-recommends < /tmp/packages && \
	install-php-extensions gd pdo_pgsql pgsql && \
	# Remove files with non-deterministic content (embedded timestamps and mtimes) to keep image digests reproducible,
	# fontconfig's caches among them (#1936)
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache \
		/var/cache/fontconfig

# php-http, built in release against the engine php-base installed: its build.rs reads MAGO_ENGINE's bin/php-config
# and links its lib/libphp.so. Its crates come from sapi/http/vendor, so cargo fetches none, and its toolchain is the
# one the repository's rust-toolchain.toml pins, which rustup installs as the engine's step does. The stage
# starts from php-base, so it builds while common builds the extensions.
FROM php-base AS http

COPY sapi/http /usr/src/php-sharp/sapi/http
COPY ext/sharp /usr/src/php-sharp/ext/sharp
COPY sharp/mago/Cargo.toml /usr/src/php-sharp/sharp/mago/Cargo.toml
COPY sharp/mago/crates/objects /usr/src/php-sharp/sharp/mago/crates/objects
COPY rust-toolchain.toml /usr/src/php-sharp/rust-toolchain.toml
WORKDIR /usr/src/php-sharp/sapi/http
RUN set -eux; \
	apt-get update; \
	apt-get install -y --no-install-recommends rustup; \
	rustup toolchain install "$(sed -n 's/^channel = "\(.*\)"$/\1/p' ../../rust-toolchain.toml)" --profile minimal --component clippy --component rustfmt; \
	MAGO_ENGINE=/usr/local cargo build --release --locked \
		--config 'source.crates-io.replace-with="vendored-sources"' --config 'source.vendored-sources.directory="vendor"'; \
	install -m 0755 target/release/php-http /usr/local/bin/php-http; \
	php-http --help

FROM common AS runner

COPY --from=http /usr/local/bin/php-http /usr/local/bin/php-http
RUN php-http --help && \
	php --ri sharp

# The image holds php-http and no app. An app's image copies its project, compiled with vendor/bin/mago compile, into
# /app, and names its front controller, the .sharp class whose main() runs each request, in its own
# CMD ["php-http", "/app/<folder>/<Front>.sharp", "--listen", "0.0.0.0:8080"], which serves plain HTTP on every address of
# the container. SIGTERM, which docker stop sends, stops the server: it takes no new connection, lets each request in
# flight finish within 30 s, then exits 0.
EXPOSE 8080
STOPSIGNAL SIGTERM

# Mago's cache folder is /var/cache/mago for every user. A copy into a folder that exists keeps the folder's mode, so a
# project's image that copies the -dev image's Lean with COPY --from=…-dev /var/cache/mago /var/cache/mago gets a folder
# www-data writes in, where COPY makes a folder it creates root's with mode 755.
ENV XDG_CACHE_HOME=/var/cache
RUN mkdir -m 0777 /var/cache/mago

# The Lean the law checker runs, where mago reads it: `lean/<archive>/` in Mago's cache folder, named as Lean's release
# archive for the platform is, which sharp/mago/crates/sharp-lean/src/library.rs pins. It is the tools stage's elan
# toolchain of the Lean version sharp/mago/crates/sharp-lean/lean/lean-toolchain pins, unpacked from that archive, so a
# new Lean version fails here until sharp/docker/tools/Dockerfile pins it too. Every user reads and writes the folder,
# so a container run with --user finds the Lean and builds the library beside it.
FROM ${BASE_IMAGE} AS lean

ARG TARGETARCH
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

COPY sharp/mago/crates/sharp-lean/lean/lean-toolchain /tmp/lean-toolchain
RUN --mount=type=bind,from=tools,source=/opt,target=/opt/tools \
	set -eux; \
	toolchain=$(< /tmp/lean-toolchain); \
	version=${toolchain##*:v}; \
	case "$TARGETARCH" in \
		amd64) archive="lean-$version-linux" ;; \
		arm64) archive="lean-$version-linux_aarch64" ;; \
		*) echo "Lean ships no Linux archive for $TARGETARCH." >&2; exit 1 ;; \
	esac; \
	installed="/opt/tools/elan/toolchains/$(sed 's|/|--|; s|:|---|' <<< "$toolchain")"; \
	if [[ ! -d $installed ]]; then \
		echo "The tools image carries no Lean $toolchain, which lean-toolchain pins. Pin it in sharp/docker/tools/Dockerfile." >&2; \
		exit 1; \
	fi; \
	mkdir -p /cache/mago/lean; \
	cp -a "$installed" "/cache/mago/lean/$archive"; \
	"/cache/mago/lean/$archive/bin/lake" --version; \
	chmod -R a+rwX /cache/mago

# ghcr.io/heyjordanparker/php-sharp:<version>-dev: the runtime image with the law checker's Lean installed, so a compile
# with laws in it downloads nothing, and excimer, the sampling profiler a framework app's development image installs.
# Mago's cache folder is /var/cache/mago for every user.
FROM runner AS dev

# PHP#: excimer, from the extensions stage with the Debian packages it links, so an app's development image builds it
# again on no release.
COPY --link --from=extensions /dev/files/ /
RUN --mount=type=bind,from=extensions,source=/dev/packages,target=/tmp/packages \
	apt-get update && \
	xargs --no-run-if-empty apt-get install -y --no-install-recommends < /tmp/packages && \
	# Remove files with non-deterministic content (embedded timestamps and mtimes) to keep image digests reproducible
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache

# The folder's contents, so the copy keeps the mode of mago/ too.
COPY --link --from=lean /cache/ /var/cache/

# The runtime image stays the stage a build without --target makes.
FROM runner
