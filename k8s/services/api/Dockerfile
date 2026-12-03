FROM rust:1.94-bookworm AS build
WORKDIR /source
COPY k8s/services/api/Cargo.toml k8s/services/api/Cargo.lock ./
COPY k8s/services/api/src ./src
RUN cargo build --locked --release

FROM debian:bookworm-slim
COPY --from=build /source/target/release/agent-platform-k8s-api /usr/local/bin/api
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/api"]
