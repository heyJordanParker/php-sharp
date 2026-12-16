# No `# syntax=` line: it makes BuildKit pull the docker/dockerfile frontend from Docker Hub with no login (#86), so
# the image builds with BuildKit's own Dockerfile frontend. The WORKFLOWS job of .github/workflows/sharp.yml fails on
# one under sharp/docker.
#
# docker-library/php 8.5/trixie/zts at f6048b5f6e3c2202ee082665a4ccc0d90de291a3, with the engine sharp/bin/build-mago
# --engine builds, which a CI job puts in the context under sharp/build/linux-<arch>-engine/install and this image
# compiles no PHP from, then a build stage that compiles php-http, PHP#'s server in sapi/http, against that engine, and a
# runtime stage that runs it. In a container the app listens on plain HTTP on 8080, and a proxy in front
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

# PHP#: the images' layers go from the ones whose input is fixed across releases to the ones each release's build
# writes. Docker's default store keys a layer by every layer beneath it, so a version raise downloads every layer above
# the first one that changed, and the 770.8 MB Lean layer above PHP's build came again on every raise (#1936). base is
# the fixed bottom: one layer of every Debian package the images run with, which are phpize's build packages, as
# docker-library's image keeps them, the libraries the engine's CLI loads, and the libraries imagick, gd and the
# PostgreSQL drivers link, each named here. The IMAGE jobs of .github/workflows/image.yml replace this stage with
# --build-context base=…, the image they push under the blob hash of this Dockerfile and the platform.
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
	apt-get upgrade -y --no-install-recommends; \
	apt-get install -y --no-install-recommends \
		$PHPIZE_DEPS \
		ca-certificates \
		curl \
		xz-utils \
# PHP#: the parser generator scripts/dev/genfiles runs in the source stage.
		bison \
# PHP#: the runtime libraries of PHP's build, which its configure options link.
		libedit2 \
		libicu76 \
		libsodium23 \
		libxml2 \
# PHP#: the runtime libraries of gd and the PostgreSQL drivers, which the extensions stage's install-php-extensions builds.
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
	apt-get dist-clean; \
	# PHP#: apt's and dpkg's logs, ldconfig's cache and fontconfig's caches differ on every build, so the layer kept no
	# digest (#1936).
	rm -rf /var/lib/apt/lists/* /var/log/apt /var/log/dpkg.log /var/log/alternatives.log /var/cache/ldconfig/aux-cache \
		/var/cache/fontconfig

ENTRYPOINT ["docker-php-entrypoint"]

FROM base AS source

COPY --exclude=sharp/build . /usr/src/php

RUN set -eux; \
	cd /usr/src/php; \
	./buildconf --force; \
	scripts/dev/genfiles; \
	rm -rf autom4te.cache; \
	cd /usr/src; \
	XZ_OPT=-0 tar -cJf php.tar.xz --owner=0 --group=0 --numeric-owner --sort=name php

# PHP#: the empty folders the images hold, at their paths under /folders with their owners and modes, which the fixed
# stage copies as one layer that no build changes: PHP's conf.d folder, the web root any user writes in
# (https://github.com/docker-library/php/issues/743), /app, and Mago's cache folder, which every user writes in.
FROM base AS folders

RUN set -eux; \
	mkdir -p /folders/usr/local/etc/php/conf.d /folders/var/www/html /folders/var/cache/mago /folders/app; \
	chown www-data:www-data /folders/var/www/html; \
	chmod 1777 /folders/var/www/html; \
	chmod 0777 /folders/var/cache/mago

# PHP#: the engine, which sharp/bin/build-mago --engine built as it ships, installed for /usr/local, whose /usr/local
# tree the images copy as one layer above every fixed one. The engine is the context's: a CI job downloads its
# platform's into sharp/build, and each file but bin/sharp, which the staging jobs strip once for the release's archive
# too, is stripped in the copy's own layer. It is a stage of its own so php-http,
# which reads nothing but the engine, builds beside the PHP source's copy and archive, not after them.
FROM base AS engine

RUN --mount=type=bind,source=sharp/build,target=/engine \
	set -eux; \
	mkdir -p "$PHP_INI_DIR/conf.d"; \
	cp -a /engine/linux-*-engine/install/. /usr/local/; \
	find \
		/usr/local \
		-type f \
		-perm '/0111' \
		! -path /usr/local/bin/sharp \
		-exec sh -euxc ' \
			strip --strip-all "$@" || : \
		' -- '{}' + \
	; \
# the install's layout, as the release archive's: the engine's php and the standard library's code in libexec/sharp, where
# php-http and Composer join them, and the engine reads its code from library-code beside its own executable, which
# realpath resolves from the php that bin links, so an app's image that runs php, install-php-extensions or
# docker-php-ext-install on bin/php runs the one engine
	mkdir -p /usr/local/libexec/sharp; \
	mv /usr/local/bin/php /usr/local/libexec/sharp/php; \
	ln -s ../libexec/sharp/php /usr/local/bin/php; \
	mv /usr/local/bin/library-code /usr/local/libexec/sharp/library-code; \
	ln -s ../libexec/sharp/library-code /usr/local/bin/library-code; \
# update pecl channel definitions https://github.com/docker-library/php/issues/443
	pecl update-channels; \
	rm -rf /tmp/pear ~/.pearrc; \
# smoke test
	php --version; \
	test "$(php -r 'echo PHP_VERSION;')" = "$PHP_VERSION"; \
	test "$(php -r 'echo PHP_ZTS;')" = 1; \
	php --ri sharp

FROM engine AS php-build

# https://github.com/docker-library/php/issues/692 (copy default example "php.ini" files somewhere easily discoverable)
COPY php.ini-development php.ini-production "$PHP_INI_DIR/"

COPY --from=source /usr/src/php.tar.xz /usr/src/

COPY sharp/docker/runtime/docker-php-source /usr/local/bin/

COPY sharp/docker/runtime/docker-php-ext-* sharp/docker/runtime/zts/docker-php-entrypoint /usr/local/bin/

COPY --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions

# PHP#: the seven extensions PHP# pins, built against php-build's engine, so an app's image builds none of them again on
# each release: PHP's three that link outside libraries and that framework images ship, gd, pdo_pgsql and pgsql, from the
# engine's own sources, and the four third-party ones from the tools stage's sources: igbinary, imagick and redis, with
# igbinary as redis's serializer, for common, and excimer for dev. Each set's folder holds its
# .so and .ini files under files/, laid out as in the image. base names the Debian packages common's extensions link,
# so the step fails when its install-php-extensions run leaves one installed beyond php-build's, and names each to add
# to base's install. dev's packages file lists the ones excimer's run leaves installed, which dev installs. The IMAGE job
# of .github/workflows/image.yml replaces the extensions stage with --build-context extensions=…, the image it pushes
# under a hash of the extensions' inputs, so a run whose engine, headers and Dockerfiles are unchanged builds none of
# them.
# imagick's `make install` generates its arginfo headers again with the gen_stub.php phpize copies into
# /tmp/pear/temp/imagick/build, which downloads the PHP-Parser it pins when that folder lacks it. So the folder links
# the tools stage's copy of that version first, and pecl deletes the link with its build folder.
# The engine installs no extension, so its extension folder is created first: install-php-extensions resolves that folder
# with realpath, which is empty for a folder that does not exist, and then finds no .so of any extension it builds.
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
	mkdir -p "$extension_dir"; \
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
	build common gd pgsql /usr/src/igbinary /usr/src/imagick /usr/src/phpredis; \
	if [ -s /tmp/common-packages ]; then \
		echo "base installs none of these packages, which gd, pgsql, igbinary, imagick or redis link. Add each to base's apt-get install in sharp/docker/runtime/runtime.Dockerfile:" >&2; \
		cat /tmp/common-packages >&2; \
		exit 1; \
	fi; \
	for name in gd pgsql igbinary imagick redis; do \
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

# php-http, built in release against the engine stage's engine: its build.rs reads MAGO_ENGINE's bin/php-config
# and links its lib/libphp.a. Its crates come from sapi/http/vendor, so cargo fetches none, and its toolchain is the
# one the repository's rust-toolchain.toml pins, which rustup installs as the engine's step does. The stage
# starts from the engine stage, so it builds while the PHP source is copied and archived and the extensions stage builds.
FROM engine AS http

COPY sapi/http /usr/src/php-sharp/sapi/http
COPY ext/sharp /usr/src/php-sharp/ext/sharp
COPY sharp/mago/Cargo.toml /usr/src/php-sharp/sharp/mago/Cargo.toml
COPY sharp/mago/crates/objects /usr/src/php-sharp/sharp/mago/crates/objects
COPY rust-toolchain.toml /usr/src/php-sharp/rust-toolchain.toml
WORKDIR /usr/src/php-sharp/sapi/http
RUN set -eux; \
	apt-get update; \
	apt-get install -y --no-install-recommends lld rustup; \
	rustup toolchain install "$(sed -n 's/^channel = "\(.*\)"$/\1/p' ../../rust-toolchain.toml)" --profile minimal --component clippy --component rustfmt; \
	MAGO_ENGINE=/usr/local SQLITE3_LIB_DIR=/usr/local/lib SQLITE3_INCLUDE_DIR=/usr/local/include cargo build --release --locked \
		--config 'source.crates-io.replace-with="vendored-sources"' --config 'source.vendored-sources.directory="vendor"'; \
	install -m 0755 target/release/php-http /usr/local/libexec/sharp/php-http; \
	/usr/local/libexec/sharp/php-http --help

# PHP#: the fixed files above base, each a layer of its own: the docker-php scripts, install-php-extensions, and the
# folders stage's folders. A copy into a folder that exists keeps the folder's mode, so a project's image that copies the
# -dev image's Lean with COPY --from=…-dev /var/cache/mago /var/cache/mago gets a folder www-data writes in, where COPY
# makes a folder it creates root's with mode 755.
FROM base AS fixed

COPY --link sharp/docker/runtime/docker-php-source sharp/docker/runtime/docker-php-ext-* /usr/local/bin/
COPY --link sharp/docker/runtime/zts/docker-php-entrypoint /usr/local/bin/
COPY --link --from=tools /runtime/install-php-extensions /usr/local/bin/install-php-extensions
COPY --link --from=tools /runtime/composer.phar /usr/local/libexec/sharp/composer.phar
COPY --link --from=folders /folders/ /

WORKDIR /app

ENV XDG_CACHE_HOME=/var/cache

# The image holds php-http and no app. An app's image copies its project, compiled with vendor/bin/sharp build, into
# /app, and names its front controller, the .sharp class whose main() runs each request, in its own
# CMD ["/usr/local/libexec/sharp/php-http", "/app/<folder>/<Front>.sharp", "--listen", "0.0.0.0:8080"], which serves plain HTTP on every address of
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
COPY --link --from=http /usr/local/libexec/sharp/php-http /usr/local/libexec/sharp/php-http
RUN /usr/local/libexec/sharp/php-http --help && \
	sharp --version && \
	php --ri sharp

# The Lean the law checker runs, where sharp reads it: `lean/<archive>/` in Mago's cache folder, named as Lean's release
# archive for the platform is, which sharp/mago/crates/sharp-lean/src/library.rs pins. It is the tools stage's elan
# toolchain of the Lean version sharp/mago/crates/sharp-lean/lean/lean-toolchain pins, so a new Lean version fails here
# until sharp/docker/tools/Dockerfile pins it too. It keeps the files a law proof reads, as sharp/docker/Dockerfile's
# lean stage does: the .olean, .olean.private, .olean.server, .ir and .ir.sig files of each module the law checker's
# imports reach, which closure.lean lists from LEAN_IMPORTS, the import lines sharp/docker/lean-imports prints. A proof
# runs none of the toolchain's programs. lean runs from the toolchain's bin, since no lean is on PATH. Every user reads
# and writes the folder, so a container run with --user finds the Lean and builds the library beside it.
FROM ${BASE_IMAGE} AS lean

ARG TARGETARCH
ARG LEAN_IMPORTS
SHELL ["/bin/bash", "-o", "pipefail", "-c"]

COPY sharp/mago/crates/sharp-lean/lean/lean-toolchain /tmp/lean-toolchain
COPY sharp/docker/closure.lean /tmp/closure.lean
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
	test -n "$LEAN_IMPORTS"; \
	printf '%s\n' "$LEAN_IMPORTS" | sed -n 's/^import //p' | grep -v '^Sharp\.' > /tmp/modules; \
	PATH="$installed/bin:$PATH" lean --run /tmp/closure.lean $(< /tmp/modules) | sed "s|^$installed/||" > /tmp/keep; \
	test -s /tmp/keep; \
	mkdir -p "/cache/mago/lean/$archive"; \
	tar -C "$installed" -cf - -T /tmp/keep | tar -C "/cache/mago/lean/$archive" -xf -; \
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
COPY --link --from=http /usr/local/libexec/sharp/php-http /usr/local/libexec/sharp/php-http
RUN /usr/local/libexec/sharp/php-http --help && \
	sharp --version && \
	php --ri sharp

# The runtime image stays the stage a build without --target makes.
FROM runner
