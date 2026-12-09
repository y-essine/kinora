# syntax=docker/dockerfile:1
# Build: docker build -f deploy/Dockerfile -t kinora-server .   (from spikes/backend)
# The cargo registry and target dir are BuildKit caches: a code change rebuilds only this crate.
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY migrations migrations
COPY src src
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked && cp target/release/kinora-server /kinora-server

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /kinora-server /kinora-server
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/kinora-server"]
