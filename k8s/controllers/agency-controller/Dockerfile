FROM rust:1.94-bookworm AS build
WORKDIR /source
COPY k8s/controllers/agency-controller/Cargo.toml k8s/controllers/agency-controller/Cargo.lock ./
COPY k8s/controllers/agency-controller/src/ ./src/
RUN cargo build --locked --release

FROM debian:bookworm-slim
COPY --from=build /source/target/release/agent-platform-agency-controller /usr/local/bin/agency-controller
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/agency-controller"]
