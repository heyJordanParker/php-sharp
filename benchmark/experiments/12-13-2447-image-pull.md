# 12-13 #2447 the pull of php-sharp-linux-test on a runner's first pull

Run 49082671133 of PR #2550 (base master 3bede9c2f44), LINUX (1/2) and LINUX (2/2) on `ubuntu-24.04`, where each `sharp/docker/run` pulled `ghcr.io/heyjordanparker/php-sharp-linux-test:a376a7dc345bedcc73bd6c4f3f61bce0b870a068` with each line of `docker pull` stamped with its second.

The image is 2,488,208,143 bytes in 3 layers, `docker history`:

| layer | size |
|---|---|
| Debian trixie base (`debian.sh`) | 120 MB |
| the apt layer (`RUN apt-get update && … install`) | 891 MB |
| the Lean modules a law proof reads (`COPY /opt/elan/`) | 1.48 GB |

| | LINUX (1/2) | LINUX (2/2) |
|---|---|---|
| pull, total | 12 s (07:44:55 to 07:45:07) | 17 s (07:45:19 to 07:45:36) |
| last layer downloaded | 07:44:56, 1 s | 07:45:30, 11 s |
| layer 1 extracted | 2 s | 2 s |
| layer 2 (891 MB) extracted | 07:45:02, 5 s after layer 1 | 07:45:31, 10 s after layer 1 |
| layer 3 (1.48 GB) extracted, the pull's end | 07:45:07, 5 s after layer 2 | 07:45:36, 5 s after layer 2 |
| first container of the image, `docker run --rm … true` | 8 s | 7 s |

Docker downloads the layers side by side and extracts them one after another. When the download is quick (shard 1) the pull is the 10 s of extraction. When the download is slow (shard 2) the pull waits on the last layer, which finishes 5 s before the pull ends. Extraction runs at about 250 MB/s, 5 s per 891 MB or 1.48 GB layer.

The first container of the image takes 7 to 8 s before `true` ends.

Cut: the apt layer installs the build jobs' compilers, cmake, headers, Rust's and Lean's installers, gh and shellcheck into the test image, which no test job runs. `sharp/docker/Dockerfile`'s `base` stage holds what every job runs, the `build` stage adds the rest on top, and the `test` stage adds the Lean modules to `base`. On the Studio (arm64) the test image builds and `ldd` on php and mago prints no missing library; the apt layer is 337 MB.
