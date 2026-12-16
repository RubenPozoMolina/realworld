# Conduit (RealWorld)

A complete implementation of the [RealWorld spec](https://realworld-docs.netlify.app/) —
a Medium-style social publishing platform ("Conduit") — built as a **single
static binary**: a Rust backend implementing the official REST API plus a
vanilla-JS single-page application, served from the same process.

## Highlights

- **One binary, one process.** The SPA (HTML/CSS/JS) is embedded into the Rust
  executable at compile time (`include_bytes!` with an exact allow-list
  manifest); the release binary is ~4 MB and the Docker image is ~25 MB.
- **No web framework.** The HTTP layer is `tiny_http` with a hand-written
  route table; requests never panic — every error path returns a proper
  JSON error response.
- **SQLite only.** `rusqlite` with a bundled SQLite: one writer connection
  behind a mutex, a pool of reader connections, WAL-friendly parameterized
  queries everywhere (no string interpolation of user input).
- **Security by default.** Argon2id password hashing, hand-written HS256 JWTs
  with constant-time signature comparison, refusal of weak/placeholder secrets,
  per-IP token-bucket rate limiting with auth-endpoint tightening, account
  lockout after repeated failed logins, strict CSP / `nosniff` /
  `no-referrer` / COOP / CORP headers, `no-store` on authenticated responses,
  1 MiB / 64 KiB body limits enforced *before* auth, path-traversal-safe
  static serving.
- **Polished frontend.** Vanilla ES modules, hash router, DOM built only with
  `textContent`/`createElement` (no `innerHTML` anywhere), design tokens via
  CSS custom properties, hover/focus/disabled states, empty/error/loading
  states, accessible markup, responsive layout.

## Architecture

```
src/
  main.rs           process bootstrap: logging, panic hook, exit codes
  config.rs         environment-driven configuration + secret validation
  server.rs         tiny_http worker pool, route table, security headers,
                    gzip/ETag for static assets, 413 enforcement
  db.rs             SQLite writer/reader-pool topology + migrations
  migrations/       embedded SQL schema
  auth/             argon2id password hashing, HS256 JWT sign/verify
  api/              handlers: users, profiles, articles, comments, tags
  ratelimit.rs      bounded token buckets + login lockout
  static_assets.rs  embedded SPA with exact allow-list, traversal defense
  seed.rs           demo data (only when REALWORLD_SEED=true and DB empty)
web/                the SPA: router, markdown renderer, api client, pages
tests/              cargo integration tests (api_spec, security, perf)
frontend-tests/     node --test suites (router, validation, markdown, api)
scripts/            smoke-test.sh, benchmark.sh, api-spec-test.sh
```

## Running

### With Docker (recommended)

```bash
cp .env.example .env      # review JWT_SECRET (generate with: openssl rand -hex 32)
docker compose up -d
open http://localhost:8000
```

The compose file publishes `${PORT:-8000}`, runs the container as the
non-root `conduit` user (uid/gid 10001, created explicitly with
`addgroup`/`adduser`), drops all capabilities, mounts the root filesystem
read-only, keeps the SQLite database on a named volume and defines a
health check against `/api/health`.

**Seed accounts** (created only when `REALWORLD_SEED=true` and the database
is empty — the default in `.env.example`):

| Username | Email             | Password     |
|----------|-------------------|--------------|
| maria    | maria@example.com | password123  |
| john     | john@example.com  | password123  |

### Without Docker

```bash
export JWT_SECRET=$(openssl rand -hex 32)
export REALWORLD_SEED=true
cargo run --release
# serving on :8080 by default; override with LISTEN_ADDR
```

## Configuration

All settings are environment variables (see `src/config.rs`):

| Variable | Default | Purpose |
|---|---|---|
| `LISTEN_ADDR` | `0.0.0.0:8080` | bind address |
| `DATABASE_PATH` | `./realworld.db` | SQLite file |
| `JWT_SECRET` | *(required)* | ≥32 bytes, placeholders refused |
| `REALWORLD_SEED` | `false` | seed demo users on empty DB |
| `TOKEN_TTL_SECONDS` | `86400` | JWT lifetime |
| `RATE_LIMIT_PER_MINUTE` | `120` | general per-IP bucket |
| `RATE_LIMIT_AUTH_PER_MINUTE` | `10` | auth endpoints per-IP bucket |
| `RATE_LIMIT_LOCKOUT_THRESHOLD` | `20` | failed logins before lockout |
| `WORKER_THREADS` | `4` | request worker count |
| `RUST_LOG` | `info` | log level |

## Testing

### Quick start

```bash
cargo test                            # unit + integration (62 tests)
node --test frontend-tests/*.test.mjs  # frontend logic (39 tests)
./scripts/audit-css.sh                  # CSS class coverage audit
./scripts/smoke-test.sh http://127.0.0.1:8000   # API smoke test against a running server
```

### Server-side tests

```bash
cargo test --test security              # injection, XSS, path traversal, token handling
cargo test --release --test perf        # 10k-article latency budgets
./scripts/benchmark.sh http://127.0.0.1:8000 300  # read-latency benchmark
./scripts/api-spec-test.sh              # runs newman if installed
```

`scripts/api-spec-test.sh` uses [newman](https://learning.postman.com/docs/developer/newman-introduction/)
when available (set `REALWORLD_COLLECTION` to the official
`conduit.postman_collection.json`); otherwise it skips loudly, since the
repository's own integration tests cover the same endpoints.

### Browser end-to-end tests (headless Chrome)

`frontend-tests/e2e-behaviour.test.mjs` drives the real UI in a headless
browser and asserts the *visible result* of every interactive control:
navbar/footer navigation, feed tabs, the tag filter, pagination, favourite
and follow buttons, commenting, article deletion (including the dialog's
Cancel / close-icon / Escape / backdrop behaviour and its no-stacking
guarantee), form validation, the mobile navigation at 360px, route guards
for anonymous visitors and rejection of tampered tokens.

Prerequisites:

```bash
npm install --no-save playwright   # into frontend-tests/, uses the system Chrome
```

The suite launches the system browser (`google-chrome` or `chromium`); no
browser download is required. It expects a server **with relaxed rate
limits**, because registering the many throw-away accounts one test makes
would otherwise trip the production auth limiter. A dedicated instance is
provided by `docker-compose.e2e.yml` (port 8100, rate limits raised, SQLite
database bind-mounted to `./e2e-data/`):

```bash
docker compose -p realworld-e2e -f docker-compose.yml -f docker-compose.e2e.yml up -d --build
REALWORLD_BASE=http://127.0.0.1:8100 node --test frontend-tests/e2e-behaviour.test.mjs
docker compose -p realworld-e2e -f docker-compose.yml -f docker-compose.e2e.yml down -v
```

`REALWORLD_BASE` selects the server under test (defaults to
`http://127.0.0.1:8000`); point it at any running instance to reuse one.
The `e2e-data/` directory is gitignored — delete it between runs if you
want a pristine database (the compose `down -v` does not remove it, because
it is a host bind mount).

### UI review checks

```bash
node frontend-tests/ui-verify.mjs        # 23 programmatic UI checks (responsive, a11y, dialogs, dark scheme)
node frontend-tests/contrast-check.mjs  # WCAG AA contrast ratios for the design tokens, light + dark
node frontend-tests/screenshots.mjs      # captures shots/01..11 PNGs of every main page for visual review
```

## Measured performance

Environment: 8-core laptop, Docker 29.8.1, SQLite in a container volume,
release build, defaults (`RATE_LIMIT_PER_MINUTE=120` throttles anything above
2 req/s per IP — raise it via `.env` for sustained benchmarking).

| Metric | Value |
|---|---|
| `GET /api/articles?limit=20`, p50 | **12 ms** |
| p95 / p99 | 15 / 16 ms |
| Sequential throughput (curl, 1 connection) | ~60 req/s (rate-limit bound) |
| 10k-article list p50 budget (integration test) | ≤250 ms, measured well under |
| Release binary size | 4.0 MB |
| Docker image size | ~25 MB |

The list endpoints issue a constant number of queries per page regardless of
dataset size (one join for articles+authors, one for tags, one for the
caller's favorites, one for following flags) — verified by the 10k-article
performance tests in `tests/perf.rs`.

## License

MIT — see [LICENSE](LICENSE).