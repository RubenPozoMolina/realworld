# syntax=docker/dockerfile:1

# ---------------------------------------------------------------------------
# Stage 1: build a fully static musl binary (no dynamic libc dependency).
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
RUN cargo build --release --target x86_64-unknown-linux-musl

# ---------------------------------------------------------------------------
# Stage 2: minimal runtime image. The app runs as an explicit non-root
# user/group; the SQLite database lives on a volume.
# ---------------------------------------------------------------------------
FROM alpine:3.20

RUN addgroup -g 10001 conduit \
    && adduser -D -u 10001 -G conduit -h /app conduit \
    && mkdir -p /app/data \
    && chown -R conduit:conduit /app

COPY --from=build /target/x86_64-unknown-linux-musl/release/realworld /app/realworld
RUN chown conduit:conduit /app/realworld

ENV LISTEN_ADDR=0.0.0.0:8000 \
    DATABASE_PATH=/app/data/realworld.db \
    RUST_LOG=info \
    REALWORLD_SEED=true

USER conduit:conduit
WORKDIR /app
EXPOSE 8000

HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --retries=3 \
    CMD wget -q -O /dev/null http://127.0.0.1:8000/api/health || exit 1

ENTRYPOINT ["/app/realworld"]