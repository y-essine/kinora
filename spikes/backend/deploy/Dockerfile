# Build: docker build -f deploy/Dockerfile -t kinora-server .   (from spikes/backend)
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY migrations migrations
COPY src src
RUN cargo build --release --locked

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /src/target/release/kinora-server /kinora-server
EXPOSE 8080
USER nonroot
ENTRYPOINT ["/kinora-server"]
