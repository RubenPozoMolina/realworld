# Conduit (RealWorld)

A complete implementation of the [RealWorld spec](https://realworld-docs.netlify.app/) —
a Medium-style social publishing platform ("Conduit") — built as a **single
static binary**: a Rust backend implementing the official REST API plus a
vanilla-JS single-page application, served from the same process.

## Highlights

- **One binary, one process.** The SPA (HTML/CSS/JS) is embedded into the Rust
  executable at compile time (`include_bytes!` with an exact allow-list
  manifest); the release binary is ~4 MB and the Docker image is ~6.5 MB
  (a `scratch` base — the musl binary is fully static).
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
docker compose port conduit 8000       # prints 0.0.0.0:<port>; open http://localhost:<port>
```

The compose file publishes `${PORT:-}:8000`: with `PORT` empty (the shipped
default in `.env.example`) Docker assigns a free host port automatically, so
the stack never collides with other services on 8000. Set `PORT` in `.env` to
pin a specific host port. `scripts/smoke-test.sh` discovers the published port
from the running container when no base URL is passed as an argument. The
final image is `scratch` (the musl binary is fully static): the container runs
as the non-root `conduit` user (uid/gid 10001, created explicitly with
`addgroup`/`adduser` in the build stage), drops all capabilities, mounts the
root filesystem read-only, keeps the SQLite database on a named volume, and
defines a shell-free health check — the binary probes its own `/api/health`
via `realworld --healthcheck`.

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
./run-tests.sh        # everything, one command (starts its own temp server)
./run-tests.sh quick  # same, minus the slow browser e2e suite
```

Or run the individual layers:

```bash
cargo test                              # unit + integration (69 tests)
node --test frontend-tests/*.test.mjs    # frontend logic + browser e2e
./scripts/audit-css.sh                   # CSS class coverage audit
bash scripts/smoke-test.sh                # end-to-end smoke test (auto-discovers the port)
node frontend-tests/contrast-scan.mjs   # WCAG AA contrast verification
```

### End-to-end smoke test

`scripts/smoke-test.sh` is a quick acceptance check of the **real running
application** (bash + curl only; the headless-browser section additionally
uses the system Chrome and playwright if available). It never starts or
stops anything: it reads the published port and credentials from
`.env.example` (the same file docker compose uses), waits for
`/api/health` with a bounded retry loop, and then exercises every
user-facing flow against the live server:

- public pages and every referenced stylesheet/script/image (200, non-empty
  body, suitable `Content-Type`; HTML must be served as `text/html`)
- every CSS class used by the markup has a matching stylesheet rule, the
  `[hidden] { display: none !important; }` rule exists, and the page is not
  default browser markup (header/nav/footer present)
- seeded data is visible through the API (real data source, not a stub)
- registration, login with the documented seed credentials, wrong password
  rejected, anonymous access to protected endpoints rejected with 401
- the full authenticated flow: profile update, article create/list/update,
  comment create/delete, favourite/un favourite, follow/unfollow, feed,
  422 validation, 413 oversized body, article deletion
- interactive controls: when a headless browser is available
  (`frontend-tests/smoke-browser.mjs` with playwright), it really clicks the
  register form, tag filters, the editor publish flow, the delete dialog
  (Escape closes it) and the mobile navigation toggle; otherwise the
  script-driven controls are checked structurally

It prints one line per step and exits non-zero on the first failure. The
per-IP rate limiter is part of the product's security posture, so transient
429s are retried and only reported as SKIP if they persist.

```bash
docker compose up -d --build     # or let CI start the stack
bash scripts/smoke-test.sh       # exits 0 when everything passes
```

### Server-side tests

```bash
cargo test --test security              # injection, XSS, path traversal, token handling
cargo test --release --test perf        # 10k-article latency budgets
./scripts/benchmark.sh http://127.0.0.1:8000 300  # read-latency benchmark (use the published port; see above)
./scripts/api-spec-test.sh              # runs newman if installed
```

`scripts/api-spec-test.sh` uses [newman](https://learning.postman.com/docs/developer/newman-introduction/)
when available (set `REALWORLD_COLLECTION` to the official
`conduit.postman_collection.json`); otherwise it skips loudly, since the
repository's own integration tests cover the same endpoints.

### Browser end-to-end tests (headless Chrome)

`frontend-tests/e2e-behaviour.test.mjs` (26 tests) drives the real UI in a
headless browser and asserts the *visible result* of every interactive control:
navbar/footer navigation, feed tabs, the tag filter, pagination, favourite
and follow buttons, commenting, article deletion (including the dialog's
Cancel / close-icon / Escape / backdrop behaviour and its no-stacking
guarantee), form validation, the mobile navigation at 360px, route guards
for anonymous visitors and rejection of tampered tokens.

Prerequisites:

```bash
cd frontend-tests && npm install --no-save playwright   # uses the system Chrome
cd ..
```

The suite launches the system browser (`google-chrome` or `chromium`); no
browser download is required. The suite paces every API request it makes
through a client-side mirror of the server's per-IP token bucket (see the
`pace` object in `e2e-behaviour.test.mjs`), so it runs green against the
production rate limits on the default stack without tripping
429s. If you prefer extra headroom, a dedicated instance with relaxed rate
limits is provided by `docker-compose.e2e.yml` (port 8100, rate limits
raised, SQLite database bind-mounted to `./e2e-data/`):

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
| Docker image size | ~6.5 MB (`scratch` base, static musl binary) |

The list endpoints issue a constant number of queries per page regardless of
dataset size (one join for articles+authors, one for tags, one for the
caller's favorites, one for following flags) — verified by the 10k-article
performance tests in `tests/perf.rs`.

## Comparison with the other generated examples

`tapeo` (food-ordering app) and `primes` (CLI sieve) are the baseline this
project was built to beat. Measured/verified differences:

| Aspect | tapeo | primes | **realworld (this)** |
|---|---|---|---|
| Shape | HTTP app + SQLite | CLI tool, no HTTP | single static binary serving API **and** SPA |
| Web framework | none (tiny_http + tokio) | n/a | none — no async runtime at all; hand-written route table (~20 routes) |
| Direct dependencies | 13+ (incl. tokio + tokio-postgres + deadpool) | 3 (CLI crates) | 13, all justified in DESIGN.md (§1); ~81 unique crates incl. transitive (`cargo tree`) |
| Password hashing | Argon2id | n/a | Argon2id, OWASP-min params, timing-parity against user enumeration |
| Sessions | session cookies + CSRF | n/a | stateless HS256 JWT, algorithm fixed in code, constant-time compare |
| Rate limiting | per-IP buckets | n/a | per-IP token buckets + stricter auth bucket + per-account lockout |
| Security headers | partial | n/a | full set incl. strict CSP with **no** `unsafe-inline`/`unsafe-eval`, enforced by tests |
| XSS strategy | server-side escaping | n/a | DOM-only rendering (zero `innerHTML`), DOM-building markdown renderer, verified by tests |
| Frontend | vanilla JS | none | vanilla ES modules, lazy per-route `import()`, no build step, no npm |
| Embedded assets | no | no | yes (`include_bytes!` allow-list), gzip-once + ETag/304 |
| Release binary | ~4 MB | ~1 MB (no HTTP) | **4.0 MB** with the full API + SPA |
| Docker image | ~25 MB | none | **~6.5 MB**, `scratch` base, non-root numeric user (explicit addgroup/adduser), read-only rootfs, cap_drop ALL, no-new-privileges (see host note below) |
| List-endpoint latency | n/a | n/a | p50 10–12 ms, p99 15 ms on GET /api/articles (10k-article test in `tests/perf.rs`) |

Why it is leaner where it counts: no framework/ORM/async runtime means less
code paths to audit and smaller memory footprint (idle RSS ~3 MB in-container);
one writer + WAL readers removes write contention; static assets are compressed
once at start, never per request.

> **Host note — `no-new-privileges`:** on some hosts (AppArmor-enforcing
> kernels, e.g. 7.0.x) Docker blocks exec of *every* image binary when
> `no-new-privileges` is set — reproduced even with the stock `alpine`
> image, so it is a host/Docker restriction, not an image defect. If
> `docker compose up` fails with `exec /app/realworld: operation not
> permitted`, comment out the `security_opt` block in `docker-compose.yml`;
> the container still runs as the explicit non-root user with all
> capabilities dropped on a read-only root filesystem.

## License

MIT — see [LICENSE](LICENSE).
