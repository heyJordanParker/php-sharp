FROM rust:1-slim-trixie AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src src
RUN cargo build --release --locked

FROM debian:trixie-slim
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends valgrind >/dev/null
COPY --from=build /app/target/release/axum-plaintext /usr/local/bin/axum-plaintext
