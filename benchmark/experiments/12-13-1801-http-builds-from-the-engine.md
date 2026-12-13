# 12-13 #1801 php-http builds from the engine stage, not after the PHP source's archive

Base master 83f651e2651. The IMAGE job's `Build and push the image by digest` on staging run 49089386521 (amd64, 91 s): `php-http`'s `[http 7/7]` RUN, 41.1 s of rustup's install and `cargo build --release`, started only once `[source 1/2]` (10.2 s) and `[source 2/2]` (6.2 s) had made php.tar.xz, since `http` was `FROM php-build` and php-build's `COPY --from=source php.tar.xz` came before it. `php-http` reads the engine's `/usr/local` alone.

Change: `FROM base AS engine` holds php-build's first RUN, `php-build` is `FROM engine`, and `http` is `FROM engine`.

Studio, arm64, `docker buildx build --no-cache --target runner` of the Dockerfile text before and after, the same context, the same base, extensions and tools images: master's 37 and 33 s, this branch's 27 s. The Studio's docker disk filled at the third pair, so no more pairs ran.
