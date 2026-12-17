# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# Stage 1: build a fully static musl binary (no dynamic libc dependency).
# The group/user are created explicitly (addgroup before adduser) with fixed
# numeric ids, and the binary is chowned to them so a non-root exec works
# even under no-new-privileges.
# ---------------------------------------------------------------------------
FROM rust:1-alpine AS build

RUN apk add --no-cache musl-dev

ENV CARGO_TARGET_DIR=/target
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
RUN mkdir -p src && echo "fn main() {}" > src/main.rs \
    && cargo build --release --target x86_64-unknown-linux-musl 2>/dev/null || true
COPY src ./src
COPY web ./web
RUN cargo build --release --target x86_64-unknown-linux-musl \
    && mkdir -p /app/data \
    && addgroup -g 10001 conduit \
    && adduser -D -u 10001 -G conduit -h /app -s /sbin/nologin conduit \
    && chown -R conduit:conduit /app

# ---------------------------------------------------------------------------
# Stage 2: `scratch` image — the binary is fully static (musl), so nothing
# else is needed at runtime. Runs as an explicit non-root numeric user; the
# SQLite database lives on a volume. The HEALTHCHECK probes the API through
# the binary itself (`--healthcheck`), without a shell.
# ---------------------------------------------------------------------------
FROM scratch

COPY --from=build /etc/passwd /etc/passwd
COPY --from=build /etc/group /etc/group
COPY --from=build --chown=10001:10001 /app/data /app/data
COPY --from=build /target/x86_64-unknown-linux-musl/release/realworld /app/realworld

ENV LISTEN_ADDR=0.0.0.0:8000 \
    DATABASE_PATH=/app/data/realworld.db \
    RUST_LOG=info \
    REALWORLD_SEED=true

USER 10001:10001
WORKDIR /app
EXPOSE 8000

HEALTHCHECK --interval=15s --timeout=5s --start-period=5s --retries=3 \
    CMD ["/app/realworld", "--healthcheck"]

ENTRYPOINT ["/app/realworld"]