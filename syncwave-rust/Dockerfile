FROM rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57 AS builder
WORKDIR /workspace
COPY . .
RUN cargo build --workspace --release --locked

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e AS runtime
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /workspace/target/release/identity-server /usr/local/bin/
COPY --from=builder /workspace/target/release/collaboration-server /usr/local/bin/
COPY --from=builder /workspace/target/release/realtime-gateway /usr/local/bin/
COPY --from=builder /workspace/target/release/identity-migrate /usr/local/bin/
COPY --from=builder /workspace/target/release/collaboration-migrate /usr/local/bin/
USER 65532:65532
CMD ["identity-server"]
