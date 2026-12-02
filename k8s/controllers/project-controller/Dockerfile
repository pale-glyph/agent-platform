FROM rust:1.94-bookworm AS build
WORKDIR /source
COPY k8s/controllers/project-controller/Cargo.toml k8s/controllers/project-controller/Cargo.lock ./
COPY k8s/controllers/project-controller/src/ ./src/
RUN cargo build --locked --release

FROM debian:bookworm-slim
COPY --from=build /source/target/release/agent-platform-project-controller /usr/local/bin/project-controller
USER 65532:65532
ENTRYPOINT ["/usr/local/bin/project-controller"]
