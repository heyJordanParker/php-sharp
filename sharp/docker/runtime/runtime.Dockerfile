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

# PHP#: the images' layers go from the ones whose input is fixed across releases to the ones each release's build
# writes. Docker's default store keys a layer by every layer beneath it, so a version raise downloads every layer above
# the first one that changed, and the 770.8 MB Lean layer above PHP's build came again on every raise (#1936). base is
# the fixed bottom: one layer of every Debian package the images run with, which are phpize's build packages, as
# docker-library's image keeps them, PHP's runtime libraries, and the libraries imagick, gd and the PostgreSQL drivers
# link, each named here.
FROM ${BASE_IMAGE} AS base

# dependencies required for running "phpize"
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

ENV PHP_INI_DIR /usr/local/etc/php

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

RUN set -eux; \
# prevent Debian's PHP packages from being installed
# https://github.com/docker-library/php/pull/542
	{ \
		echo 'Package: php*'; \
		echo 'Pin: release *'; \
		echo 'Pin-Priority: -1'; \
	} > /etc/apt/preferences.d/no-debian-php; \
	apt-get update; \
	apt-get install -y --no-install-recommends \
		$PHPIZE_DEPS \
		ca-certificates \
		curl \
		xz-utils \
# PHP#: the runtime libraries of PHP's build, which its configure options link.
		libargon2-1 \
		libicu76 \
		libonig5 \
		libreadline8t64 \
		libsodium23 \
		libxml2 \
		libzip5 \
# PHP#: the runtime libraries of gd and the PostgreSQL drivers, which php-build's install-php-extensions builds.
		libavif16 \
		libpq5 \
		libxpm4 \
# PHP#: the runtime libraries of imagick, igbinary and redis, which install-php-extensions installs for them.
		fontconfig \
		fontconfig-config \
		fonts-dejavu-core \
		fonts-dejavu-mono \
		fonts-urw-base35 \
		ghostscript \
		imagemagick-7-common \
		libaom3 \
		libavahi-client3 \
		libavahi-common-data \
		libavahi-common3 \
		libcairo2 \
		libcups2t64 \
		libdatrie1 \
		libdav1d7 \
		libdbus-1-3 \
		libde265-0 \
		libdeflate0 \
		libdjvulibre-text \
		libdjvulibre21 \
		libexpat1 \
		libfftw3-double3 \
		libfontconfig1 \
		libfontenc1 \
		libfreetype6 \
		libfribidi0 \
		libglib2.0-0t64 \
		libgraphite2-3 \
		libgs-common \
		libgs10 \
		libgs10-common \
		libharfbuzz0b \
		libheif-plugin-aomenc \
		libheif-plugin-dav1d \
		libheif-plugin-libde265 \
		libheif1 \
		libice6 \
		libidn12 \
		libijs-0.35 \
		libimath-3-1-29t64 \
		libjbig0 \
		libjbig2dec0 \
		libjpeg62-turbo \
		liblcms2-2 \
		liblerc4 \
		liblqr-1-0 \
		libltdl7 \
		libmagickcore-7.q16-10 \
		libmagickcore-7.q16-10-extra \
		libmagickwand-7.q16-10 \
		libopenexr-3-1-30 \
		libopenjp2-7 \
		libpango-1.0-0 \
		libpangocairo-1.0-0 \
		libpangoft2-1.0-0 \
		libpaper2 \
		libpixman-1-0 \
		libpng16-16t64 \
		libraw23t64 \
		libsharpyuv0 \
		libsm6 \
		libthai-data \
		libthai0 \
		libtiff6 \
		libwebp7 \
		libwebpdemux2 \
		libwebpmux3 \
		libwmflite-0.2-7 \
		libx11-6 \
		libx11-data \
		libxau6 \
		libxcb-render0 \
		libxcb-shm0 \
		libxcb1 \
		libxdmcp6 \
		libxext6 \
		libxrender1 \
		libxt6t64 \
		poppler-data \
		x11-common \
		xfonts-encodings \
		xfonts-utils \
	; \
	# PHP#: remove once the Debian base image ships apt 3.0.4, the CVE-2026-109518 fix.
	apt-get install -y --no-install-recommends --only-upgrade apt libapt-pkg7.0; \
	# TODO: remove once the php base images ship the CVE-2026-111497 fix
	apt-get install -y --no-install-recommends --only-upgrade libbrotli1; \
	apt-get dist-clean; \
	# PHP#: apt's and dpkg's logs, ldconfig's cache and fontconfig's caches differ on every build, so the layer kept no
	# digest (#1936).
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache \
		/var/cache/fontconfig

ENTRYPOINT ["docker-php-entrypoint"]

# PHP#: the empty folders the images hold, at their paths under /folders with their owners and modes, which the fixed
# stage copies as one layer that no build changes: PHP's conf.d folder, the web root any user writes in
# (https://github.com/docker-library/php/issues/743), /app, and Mago's cache folder, which every user writes in.
FROM base AS folders

RUN set -eux; \
	mkdir -p /folders/usr/local/etc/php/conf.d /folders/var/www/html /folders/var/cache/mago /folders/app; \
	chown www-data:www-data /folders/var/www/html; \
	chmod 1777 /folders/var/www/html; \
	chmod 0777 /folders/var/cache/mago

# PHP#: PHP's build, sodium's enable and the gd and PostgreSQL drivers' builds, whose /usr/local tree the images copy as
# one layer above every fixed one. The build packages it installs, and its apt and dpkg state, never leave the stage.
FROM base AS php-build

RUN mkdir -p "$PHP_INI_DIR/conf.d"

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

COPY --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions

# PHP#: the extensions beside PHP's own that link outside libraries and that framework images ship, so an app's image
# builds none of them again on each release: the PostgreSQL drivers and gd, built from the engine's own sources, whose
# runtime libraries base installs. imagick, and redis with igbinary as its serializer, come built from the extensions
# stage.
RUN install-php-extensions gd pdo_pgsql pgsql

# PHP#: the four pinned third-party extensions, built against php-build's engine from the tools stage's sources: igbinary,
# imagick and redis, with igbinary as redis's serializer, for common, and excimer for dev. Each set's folder holds its
# .so and .ini files under files/, laid out as in the image. base names the Debian packages common's extensions link,
# so the step fails when its install-php-extensions run leaves one installed beyond php-build's, and names each to add
# to base's install. dev's packages file lists the ones excimer's run leaves installed, which dev installs. The IMAGE job
# of .github/workflows/image.yml replaces the extensions stage with --build-context extensions=…, the image it pushes
# under a hash of the extensions' inputs, so a run whose engine headers, configure options and Dockerfiles are unchanged
# builds none of them.
# imagick's `make install` generates its arginfo headers again with the gen_stub.php phpize copies into
# /tmp/pear/temp/imagick/build, which downloads the PHP-Parser it pins when that folder lacks it. So the folder links
# the tools stage's copy of that version first, and pecl deletes the link with its build folder.
FROM php-build AS extension-build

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
		installed | comm -13 /tmp/before - > "/tmp/$group-packages"; \
	}; \
	build common /usr/src/igbinary /usr/src/imagick /usr/src/phpredis; \
	if [ -s /tmp/common-packages ]; then \
		echo "base installs none of these packages, which igbinary, imagick or redis link. Add each to base's apt-get install in sharp/docker/runtime/runtime.Dockerfile:" >&2; \
		cat /tmp/common-packages >&2; \
		exit 1; \
	fi; \
	for name in igbinary imagick redis; do \
		cp "$extension_dir/$name.so" "/extensions/common/files$extension_dir/"; \
		cp "$PHP_INI_DIR/conf.d/docker-php-ext-$name.ini" "/extensions/common/files$PHP_INI_DIR/conf.d/"; \
	done; \
	build dev /usr/src/excimer; \
	mv /tmp/dev-packages /extensions/dev/packages; \
	cp "$extension_dir/excimer.so" "/extensions/dev/files$extension_dir/"; \
	cp "$PHP_INI_DIR/conf.d/docker-php-ext-excimer.ini" "/extensions/dev/files$PHP_INI_DIR/conf.d/"; \
	cat /extensions/dev/packages

FROM scratch AS extensions

COPY --from=extension-build /extensions/ /

# php-http, built in release against the engine php-build installed: its build.rs reads MAGO_ENGINE's bin/php-config
# and links its lib/libphp.so. Its crates come from sapi/http/vendor, so cargo fetches none, and its toolchain is the
# one the repository's rust-toolchain.toml pins, which rustup installs as the engine's step does. The stage
# starts from php-build, so it builds while the extensions stage builds.
FROM php-build AS http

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

# PHP#: the fixed files above base, each a layer of its own: the docker-php scripts, install-php-extensions, and the
# folders stage's folders. A copy into a folder that exists keeps the folder's mode, so a project's image that copies the
# -dev image's Lean with COPY --from=…-dev /var/cache/mago /var/cache/mago gets a folder www-data writes in, where COPY
# makes a folder it creates root's with mode 755.
FROM base AS fixed

COPY --link sharp/docker/runtime/docker-php-source sharp/docker/runtime/docker-php-ext-* /usr/local/bin/
COPY --link sharp/docker/runtime/zts/docker-php-entrypoint /usr/local/bin/
COPY --link --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions
COPY --link --from=folders /folders/ /

WORKDIR /app

ENV XDG_CACHE_HOME=/var/cache

# The image holds php-http and no app. An app's image copies its project, compiled with vendor/bin/mago compile, into
# /app, and names its front controller, the .sharp class whose main() runs each request, in its own
# CMD ["php-http", "/app/<folder>/<Front>.sharp", "--listen", "0.0.0.0:8080"], which serves plain HTTP on every address of
# the container. SIGTERM, which docker stop sends, stops the server: it takes no new connection, lets each request in
# flight finish within 30 s, then exits 0.
EXPOSE 8080
STOPSIGNAL SIGTERM

# PHP#: the runtime image: the fixed layers, then what each release's build writes, the PHP source, php-build's
# /usr/local, the extensions and php-http.
FROM fixed AS runner

COPY --link --from=source /usr/src/php.tar.xz /usr/src/
COPY --link --from=php-build /usr/local/ /usr/local/
COPY --link --from=extensions /common/files/ /
COPY --link --from=http /usr/local/bin/php-http /usr/local/bin/php-http
RUN php-http --help && \
	php --ri sharp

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
# The Lean, and the Debian packages excimer links, sit on the fixed layers beneath every layer a release's build writes,
# so a raise downloads neither again.
FROM fixed AS dev

RUN --mount=type=bind,from=extensions,source=/dev/packages,target=/tmp/packages \
	apt-get update && \
	xargs --no-run-if-empty apt-get install -y --no-install-recommends < /tmp/packages && \
	# Remove files with non-deterministic content (embedded timestamps and mtimes) to keep image digests reproducible
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache

# The folder's contents, so the copy keeps the mode of mago/ too.
COPY --link --from=lean /cache/ /var/cache/

COPY --link --from=source /usr/src/php.tar.xz /usr/src/
COPY --link --from=php-build /usr/local/ /usr/local/
COPY --link --from=extensions /common/files/ /
COPY --link --from=extensions /dev/files/ /
COPY --link --from=http /usr/local/bin/php-http /usr/local/bin/php-http
RUN php-http --help && \
	php --ri sharp

# The runtime image stays the stage a build without --target makes.
FROM runner
