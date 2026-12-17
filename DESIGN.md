# DESIGN.md — realworld (Conduit)

Implementation of the RealWorld "Conduit" application: a Rust backend that implements the
official RealWorld REST API and a vanilla JavaScript single page frontend, packaged as a
single statically linked binary that serves both the API and the frontend assets.

The explicit goal of this implementation is to be **measurably more efficient** (CPU, memory,
disk, image size, latency, bytes sent to the browser) and **more secure** than the baseline
examples (`tapeo`, `primes`). Every design decision below is justified by one of those two
goals; the measured numbers land in `README.md` after the benchmark script exists.

---

## 1. Chosen stack

| Layer        | Choice                                                                       | Why |
|--------------|------------------------------------------------------------------------------|-----|
| Backend      | **Rust**, `edition 2021`, `#![forbid(unsafe_code)]` at crate root           | Memory safety by construction; no GC pauses; tiny static binary. |
| HTTP server  | **`tiny_http`** used directly (no framework)                                | Small, stable, thread-per-request with keep-alive. A framework (actix/axum/rocket) would add hundreds of transitive crates and megabytes for zero benefit at this API size. Chosen over `hyper` because `hyper` drags in `tokio`, `h2`, etc.; over a hand-rolled HTTP/1.1 parser because parsing correctness (keep-alive, timeouts, header limits) is exactly where security bugs live — tiny_http is audited and its surface is small. |
| Database     | **SQLite** via **`rusqlite`** with the `bundled` feature                     | Zero external service, single file = the only writable path in the container. Bundled avoids a dynamic `libsqlite3` dependency, keeping the runtime image minimal. |
| Serialization| **`serde` + `serde_json`**                                                   | Industry standard, compile-time codegen (no runtime reflection), `deny_unknown_fields` support for the mass-assignment defense. |
| Passwords    | **`argon2`** (RustCrypto)                                                      | Argon2id, OWASP minimum parameters (19 MiB memory, t=2, p=1), constant-time verify. |
| JWT          | **Hand-written HS256** over `hmac` + `sha2` + `base64`                          | ~100 lines. A JWT crate would add `jsonwebtoken`'s full tree (jwk, rings/openssl or rustcrypto dual backend) for features we must *not* use. We fix the algorithm ourselves and never read it from the token header, which is the class of bug that produced `alg=none` incidents. |
| Logging      | **`log` + `env_logger`**                                                          | Facade + minimal sink. No secrets, passwords, tokens or bodies are ever logged. |
| Compression  | **`flate2`** (gzip, one-time)                                                          | Assets are compressed **once at start** into memory, never per request. |
| Frontend     | **Vanilla JS ES modules**, no framework, no bundler, no npm, no CDN, no build step | Bytes on the wire, zero supply chain, satisfies CSP with no `unsafe-inline`. |
| Frontend tests | **`node --test`** (Node's built-in runner)                                | No npm packages required. |
| Release      | `opt-level=3`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `strip=true`; target `x86_64-unknown-linux-musl` | Static binary, minimal runtime image. |

### Dependency budget (verified with `cargo tree`: 13 direct, ~81 unique crates incl. transitive)

Direct dependencies (**13**): `tiny_http`, `serde`, `serde_json`, `rusqlite` (bundled SQLite),
`argon2`, `hmac` + `sha2` (hand-written JWT), `base64`, `rand_core` (salt generation),
`log` + `env_logger`, `flate2` (gzip-once), `ctrlc` (graceful shutdown). Deliberately excluded:
every web framework, every ORM, every async runtime, every JWT library, any HTTP client at
runtime (the smoke tests use `curl`, the integration tests use a tiny hand-written client over
`std::net::TcpStream`).

Explicitly allowed but rejected, with reasons:

- **actix/axum/rocket/tide/poem** — hundreds of transitive crates, runtime overhead, larger
  binary; the API has ~20 endpoints, a plain router is ~150 lines.
- **Diesel/SeaX** — SQL strings via `rusqlite` are parameterized and explicit; an ORM would
  hide the exact queries the performance budget depends on and add codegen.
- **jsonwebtoken** — see JWT row above.
- **reqwest** — not needed at runtime; image-filling.

---

## 2. Process model

Thread-per-request with a **bounded** pool: a fixed worker count (`WORKER_THREADS`, default
4) consuming requests from a channel filled by the listener thread; `tiny_http` keep-alive
connections are handled by the workers. Blocking SQLite work therefore never runs on a thread
serving unrelated concurrency without bound (the pool size *is* the bound). Graceful shutdown
on SIGTERM: stop accepting, drain in-flight requests with a deadline, close SQLite with a WAL
checkpoint, exit 0.

Connection topology:

- **One writer connection** (`BusyHandler` mutex-guarded) — all mutations serialized, which
  removes all write contention and lock-ordering risk.
- **A small pool of read connections** (`READ_POOL_SIZE`, default 2) behind a semaphore;
  WAL mode lets them read concurrently with the writer.
- `PRAGMA journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout`,
  `cached_statements=64`. Prepared statements are cached per connection and reused for the
  process lifetime.

Every query in the hot paths is indexed and planned in §4. The list endpoints use a fixed
number of queries independent of page size and dataset (see §4 "no N+1").

---

## 3. Project structure

```
realworld/
├── DESIGN.md                      # this document
├── README.md                      # run, test, benchmark instructions + measured numbers
├── Cargo.toml                     # workspace-free single crate; release profile as above
├── Dockerfile                     # multi-stage: rust:1-alpine (musl build) -> scratch, non-root numeric user
├── docker-compose.yml             # read_only, cap_drop ALL, no-new-privileges, resource limits
├── .env.example                   # fake JWT_SECRET that the server *must* refuse + generation note
├── .gitignore
├── src/
│   ├── lib.rs                     # crate root (#![forbid(unsafe_code)]), `run()` bootstrap API
│   ├── main.rs                    # bootstrap: logging, panic hook, config, seed, exit codes
│   ├── config.rs                  # env vars with validation & sane defaults (fail fast)
│   ├── error.rs                   # one error enum -> exact RealWorld JSON shapes; no internals leak
│   ├── server.rs                  # routing table, method matching, request limits, security headers
│   ├── static_assets.rs            # include_bytes! of web/, gzip-once, ETag/304, allow-listed resolver
│   ├── db.rs                      # connections, pragmas, migrations runner, statement cache
│   ├── migrations/                # 0001_init.sql embedded with include_str!, applied on start
│   ├── ratelimit.rs                # in-memory token bucket per client address + per-account lockout, bounded maps
│   ├── seed.rs                    # only when REALWORLD_SEED=true
│   ├── slug.rs                    # title -> unique slug, changing with the title
│   ├── queryutil.rs               # rusqlite row helpers (no-rows -> None, errors -> AppError)
│   ├── validate.rs                # per-field validators + limits (username, email, password, title, …)
│   ├── models/mod.rs              # serde DTOs with deny_unknown_fields; server fields absent from requests
│   ├── auth/
│   │   ├── password.rs            # argon2id (m=19 MiB, t=2, p=1), dummy-hash timing parity
│   │   └── jwt.rs                 # HS256 sign/verify, exp/iat/sub, constant-time compare, alg fixed
│   └── api/
│       ├── mod.rs                 # handler context, auth extraction, AppState, health
│       ├── users.rs               # login, register, get/put user
│       ├── profiles.rs            # get profile, follow/unfollow
│       ├── articles.rs            # list w/ filters, feed, CRUD by slug, slug generation
│       ├── comments.rs            # list/create/delete
│       └── tags.rs                # popular tags
├── web/                           # the Conduit SPA (static, embedded into the binary)
│   ├── index.html                 # no inline script/style/event handlers (CSP-strict)
│   ├── css/index.css              # the Conduit theme/design system, every class defined
│   └── js/
│       ├── app.js                 # entry: bootstraps router, session restore
│       ├── router.js              # hand-written hash router (pure module, node-testable)
│       ├── api.js                 # fetch wrapper, Token header, error normalization (node-testable)
│       ├── session.js             # token in localStorage, login/logout state
│       ├── dom.js                 # h()/template-literal helpers, textContent-only rendering
│       ├── markdown.js            # DOM-building markdown subset (pure, node-testable)
│       ├── validation.js          # client-side mirror of server rules (pure, node-testable)
│       ├── dialog.js              # accessible confirm dialog (focus trap, promise-based)
│       ├── icons.js               # inline SVG icons built with the DOM API (never innerHTML)
│       └── pages/                 # one module per route, loaded via dynamic import()
│           ├── home.js  login.js  register.js  settings.js
│           ├── editor.js  article.js  profile.js  shared.js
├── tests/                          # integration tests: real server, random port, temp SQLite
│   ├── harness/mod.rs             # in-process server spawn + tiny blocking TCP HTTP client
│   ├── api_spec.rs               # every endpoint, exact response shapes, filters, pagination
│   ├── security.rs               # injection, XSS payloads, traversal, headers, weak secret, CORS, 429
│   └── perf.rs                   # 10k articles, latency budget, constant query count
├── frontend-tests/                 # node --test, zero npm packages
│   ├── router.test.mjs  markdown.test.mjs  validation.test.mjs  api-client.test.mjs
│   ├── assets.test.mjs           # every referenced asset exists locally; no inline script/style
│   ├── e2e-behaviour.test.mjs + e2e-helpers.mjs + smoke-browser.mjs   # headless browser flow
│   └── screenshots.mjs  ui-verify.mjs  contrast-check.mjs             # UI review helpers
└── scripts/
    ├── smoke-test.sh              # end-to-end over the running stack (curl)
    ├── benchmark.sh               # binary size, image size, idle RSS, cold start, transfer, latency
    ├── api-spec-test.sh           # official Postman collection via newman, skips loudly if absent
    └── audit-css.sh               # every CSS class used by the markup is defined in the theme
```

Single crate: tests in `tests/` run the server in-process or spawn it; one binary artifact.

---

## 4. Data model (SQLite)

Tables (all foreign keys ON, deletes cascade as specified):

```sql
users(id INTEGER PK, username TEXT UNIQUE NOT NULL, email TEXT UNIQUE NOT NULL,
      password_hash TEXT NOT NULL, bio TEXT, image TEXT, created_at TEXT NOT NULL)

articles(id INTEGER PK, slug TEXT UNIQUE NOT NULL, title TEXT NOT NULL,
         description TEXT NOT NULL, body TEXT NOT NULL,
         author_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
         created_at TEXT NOT NULL, updated_at TEXT NOT NULL)

tags(id INTEGER PK, name TEXT UNIQUE NOT NULL)          -- lowercased for lookup

article_tags(article_id INTEGER REFERENCES articles ON DELETE CASCADE,
             tag_id INTEGER REFERENCES tags ON DELETE CASCADE,
             PRIMARY KEY (article_id, tag_id))

favorites(user_id REFERENCES users ON DELETE CASCADE,
          article_id REFERENCES articles ON DELETE CASCADE,
          created_at TEXT NOT NULL, PRIMARY KEY (user_id, article_id))

follows(follower_id REFERENCES users ON DELETE CASCADE,
        followed_id REFERENCES users ON DELETE CASCADE,
        created_at TEXT NOT NULL, PRIMARY KEY (follower_id, followed_id),
        CHECK (follower_id != followed_id))

comments(id INTEGER PK, article_id REFERENCES articles ON DELETE CASCADE,
         author_id REFERENCES users ON DELETE CASCADE,
         body TEXT NOT NULL, created_at TEXT NOT NULL)
```

Indexes (one per query the API actually issues — no speculative indexes):

- `idx_articles_created (created_at DESC, id DESC)` — home feed & pagination.
- `idx_articles_author (author_id, created_at DESC)` — profile/author filter, your feed.
- `idx_comments_article (article_id, created_at, id)` — comment listing in order.
- `idx_favorites_article (article_id)` and PK covers `idx_favorites_user`.
- `idx_follows_following (followed_id)` for "followed by me" counts, PK covers follower side.
- `idx_article_tags_tag (tag_id)` — tag filter joins through it.
- Unique indexes on `users.username`, `users.email`, `articles.slug`, `tags.name` back the
  "has already been taken" 422s; the uniqueness check is the INSERT itself (no TOCTOU race).

### No N+1, constant query count

`GET /api/articles` (with any combination of `tag`, `author`, `favorited`) and `/api/articles/feed`
execute a fixed set of **≤5 statements** regardless of dataset:

1. page of article rows (with `LIMIT ? OFFSET ?`);
2. authors of that page (`WHERE id IN (...)`, built placeholders, bounded by `limit ≤ 100`);
3. tag names per article (`JOIN` over the same page's ids);
4. favorite counts per article (`GROUP BY article_id` over the same ids);
5. when authenticated, whether the caller favorited each id + the `following` flag per author
   (two more small `IN` queries or one composite).

All operate on ≤ `limit` ids from step 1, so cost is O(page), never O(table). The perf test
asserts this by counting statements via a `SQLite` trace hook while the dataset grows.

Timestamps are ISO 8601 with milliseconds and `Z`, generated server-side in UTC; `updated_at`
changes when the title or body changes and the slug is re-derived from the new title.

---

## 5. HTTP layer and routing

Routing is an explicit table of `(method, pattern)` → handler compiled once at start into a
`Vec` matched linearly (≈20 entries; a trie would be premature). Patterns: `/api/...` exact,
`/api/profiles/:username`, `/api/articles/:slug`, `/api/articles/:slug/comments[/:id]`,
`/api/articles/:slug/favorite`, `/api/articles/feed`.

Request handling rules, uniform for every endpoint:

- Body limit: **1 MiB** for user-payload endpoints, **64 KiB** elsewhere → 413 over the limit
  (checked via `Content-Length` *and* a bounded read, so neither is trusted alone).
- Content-Type must be `application/json` on bodies → 415/422 otherwise; invalid UTF-8 → 422.
- Request DTOs use `#[serde(deny_unknown_fields)]` — mass assignment is structurally
  impossible; server-owned fields (id, slug, timestamps, counters, author) have no request-side
  counterpart to begin with.
- Errors funnel through one enum: `Validation(field→[msg])` → 422 `{"errors":{...}}`,
  `Unauthorized` → 401, `Forbidden` → 403, `NotFound` → 404, `PayloadTooLarge` → 413,
  `TooManyRequests` → 429 + `Retry-After`. A catch-all returns 500 with `{"errors":{"body":
  ["internal error"]}}` — never a stack trace, never internals. Panic hook logs and keeps serving.
- Every response carries `Content-Length`, and every response (API, static, error) carries the
  security headers of §6. `Server:` header does not disclose the version.
- `Cache-Control: no-store` on all authenticated API responses.

Static serving: assets are embedded with `include_bytes!` in the binary (optionally served from
`STATIC_DIR` in dev). A resolver maps URL path → asset key, rejecting `..`, absolute paths,
backslashes, percent-encoded separators and dotfiles *before* lookup (pure function, unit and
integration tested). Assets are gzip-compressed once at start into a `HashMap`; `ETag`/304,
immutable caching for fingerprinted assets, `no-cache` for `index.html`. Any unknown path falls
back to `index.html` (the SPA owns hash routing), with `no-cache`.

---

## 6. Security architecture

### Threat model

| Asset | Attackers | Mitigations | Out of scope |
|---|---|---|---|
| Password hashes | DB reader, timing oracle | Argon2id (m=19456 KiB, t=2, p=1), per-password salt, constant-time verify, dummy-hash verify on unknown email for timing parity | Offline attack on a dumped DB with parameters < OWASP minimum |
| Session tokens | forgery, replay, downgrade | HS256 only, algorithm fixed in code (never read from header), `alg=none`/wrong-secret/expired/tampered rejected, constant-time signature compare, `exp` default 24 h, deleted user ⇒ token rejected, secret must be ≥32 bytes and not a known placeholder from env | Refresh tokens, token revocation lists |
| User content (titles, bodies, comments, bios, usernames, image URLs) | stored XSS | Frontend never uses `innerHTML` with API data; all DOM via `textContent`/`createElement`; hand-written markdown renderer builds DOM nodes, links only `http`/`https`/`mailto` with `rel="noopener noreferrer nofollow"`; avatar/image URLs validated to http(s) before `src`; strict CSP makes the whole class a second defense | Markdown from third-party embeds (we render a limited subset, no raw HTML pass-through) |
| SQL store | injection | 100% parameterized statements; sort/filter values come from compile-time whitelists; no string-built SQL anywhere | — |
| Server availability | flooding, oversized bodies | Rate limiter per client address (429 + `Retry-After`), stricter buckets for login/register, per-account failed-login counter with temporary lock, body/header limits, timeouts, bounded worker pool, SQLite `busy_timeout` | Distributed DDoS (needs an edge), TLS termination (reverse proxy) |
| Static server | path traversal, dotfiles | Resolver rejects `..`, `%2e%2e`, encoded separators, backslashes, absolute paths, dotfiles; embedded assets are an allow-list by construction | — |
| Origin abuse | CSRF via cross-site | CORS **disabled by default** (same origin); opt-in `CORS_ALLOWED_ORIGINS` (never `*` with credentials); auth via `Authorization` header, never cookies, so classic CSRF does not apply | Cookie-based sessions |

### Authentication & accounts

- Registration/login accept only the documented fields; password 8–128 chars; username
  `1..40` matching `[A-Za-z0-9_-]`; email syntax + length check; bio ≤ 1000; image must be an
  `http(s)` URL ≤ 2048 chars; title 1–200, description 1–500, body 1–100000, ≤ 20 tags of
  1–40 chars, comment 1–5000. Duplicate username/email map to `has already been taken` 422.
- Failure message for login is identical for unknown email and wrong password; unknown email
  still runs an Argon2 verify against a dummy hash so latency parity holds (tested with a
  tolerance in `tests/security.rs`).
- Every write re-checks ownership server-side (author of article/comment, owner of settings);
  ids/slugs from the client are never trusted as authorization input.

### Headers on every response

```
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self';
  img-src 'self' https: data:; connect-src 'self'; base-uri 'none';
  form-action 'self'; frame-ancestors 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
Permissions-Policy: geolocation=(), microphone=(), camera=(), interest-cohort=()
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
Strict-Transport-Security: max-age=31536000; includeSubDomains   (only when TLS,
  detected via configured TRUSTED_PROXY sending X-Forwarded-Proto: https)
Cache-Control: no-store   (authenticated API responses)
```

No `unsafe-inline`/`unsafe-eval` is possible because the frontend ships as separate `.js`/`.css`
files with zero inline script/style/handlers — enforced by `frontend-tests/assets.test.mjs`
grepping the served HTML.

### Configuration (env only, fail-fast at startup)

`JWT_SECRET` (≥32 bytes, refuses missing/short/placeholder values — the server exits non-zero),
`DATABASE_PATH`, `LISTEN_ADDR`, `TOKEN_TTL_SECONDS` (default 86400), `CORS_ALLOWED_ORIGINS`,
`TRUSTED_PROXY`, `RATE_LIMIT_*` (requests/min per IP, stricter login/register buckets, lockout
policy), `REALWORLD_SEED` (default false), `STATIC_DIR` (optional override for dev),
`RUST_LOG`. No secret is ever logged; request bodies are never logged.

---

## 7. Efficiency decisions

| Lever | Decision | Budget it serves |
|---|---|---|
| Binary size | musl static, `lto=fat`, `codegen-units=1`, `strip`, opt-level 3, assets embedded | < 8 MB binary |
| Image size | multi-stage build, minimal non-root base, one writable volume for the SQLite file | < 20 MB image |
| Idle memory | single process, no runtime, small pool, SQLite WAL | < 30 MB RSS |
| Cold start | static binary, migrations are tiny embedded SQL applied in <10 ms on a fresh DB | < 200 ms |
| Latency | parameterized+cached statements, indexes matched to queries, single writer removes lock contention, thread-per-request without an async runtime | p99 < 20 ms for GET /api/articles on 10k articles |
| Bytes to browser | gzip-once assets (never per request), ETag/304, immutable caching, zero JS dependencies, hand-written markdown renderer (~2 KB), dynamic `import()` per route so only visited pages load | frontend transfer < 60 KB compressed; total JS < 25 KB raw |
| Concurrency cost | bounded worker pool (default 4), connection limit, body/header limits, timeouts — bounded work by construction | predictable memory under load |

`scripts/benchmark.sh` measures: binary size, image size, idle RSS (from `/proc/<pid>/status`),
cold start (exec → first 200 on `/api/health`), frontend transfer size (curl with
`Accept-Encoding: gzip` summed), and p50/p99/throughput of the main endpoints against a seeded
10k database, using `oha`/`hey`/`wrk` when present and a built-in Rust load generator as
fallback. It fails the build when a budget is exceeded.

---

## 8. Frontend architecture

- **Hash router** (`router.js`): tiny hand-written matcher (`#/`, `#/login`, `#/register`,
  `#/settings`, `#/editor`, `#/editor/:slug`, `#/article/:slug`, `#/profile/:username`,
  `#/profile/:username/favorites`), pure module — no DOM globals — so it is unit-testable under
  `node --test`. Each route's page module is fetched with dynamic `import()` (lazy loading is
  native, no bundler needed). Route guards redirect anonymous users from private pages and
  signed-in users away from login/register.
- **Rendering**: `dom.js` provides `h()` and template-literal helpers; **all** API data reaches
  the DOM via `textContent`/attribute setters, never `innerHTML`. Lists update in place;
  `DocumentFragment` for inserts. The markdown renderer parses the supported subset (headings,
  paragraphs, emphasis, code blocks/inline, lists, links, images) into DOM nodes, allow-lists
  link schemes, and forces `rel="noopener noreferrer nofollow"`; image/avatar `src` values are
  validated as http(s) before assignment.
- **API client** (`api.js`): `fetch` wrapper injecting `Authorization: Token …`, normalizing
  422 `{errors:{field:[…]}}` into the Conduit `error-messages` list, 401 → sign-out redirect.
  Token in `localStorage` per the official frontend spec.
- **Look and feel**: the official Conduit theme CSS is vendored into `web/css/` as a static
  file; every class used by the markup is defined there (checked by `assets.test.mjs`); no CDN,
  no web fonts.
- Tests: `node --test` for router, markdown, validation, API client and asset/CSP checks
  (`frontend-tests/*.test.mjs`, zero npm packages); an optional headless-browser E2E flow
  (register → create article → appear on home → comment → favorite → follow → settings → delete →
  sign out, failing on any console error or CSP violation) runs when a browser is available and
  says clearly when skipped.

---

## 9. Testing strategy

1. **Unit** (`src` `#[cfg(test)]`): slug generator, validators, JWT create/verify (tamper,
   wrong secret, `alg=none`, expired), argon2 hash/verify, rate limiter, static path resolver
   traversal attempts, markdown parse tree logic, config validation (weak secret refusal).
2. **Integration** (`tests/`, run by plain `cargo test`): each test starts the real server on
   a random port with a temp SQLite file and talks HTTP over `std::net`. Coverage matrix:
   every endpoint and response shape; optional-auth endpoints both ways; every 422 field case;
   duplicates; `following`/`favorited` flags; tag/author/favorited filters; pagination +
   `articlesCount`; feed; slug change on title edit; comment ordering; 401/403/404; cascading
   deletes; follow/favorite idempotency.
3. **Security** (`tests/security.rs`): SQLi payloads in every field and query param, oversized
   bodies, malformed JSON, unknown fields, wrong content types, stored XSS payloads returned
   unchanged as JSON (frontend escapes — asserted by frontend tests), traversal against the
   static server (`/../`, `/%2e%2e/`, `/..%2f`, `//etc/passwd`), exact security-header values
   on API/static/error responses, token tampering, login timing parity with tolerance, 429
   behavior, weak `JWT_SECRET` refusal to boot, CORS absent by default.
4. **Performance** (`tests/perf.rs` + `scripts/benchmark.sh`): 10k-article seed, latency
   budget on list/feed/tag endpoints, constant statement count via trace hook.
5. **Frontend** (`frontend-tests/`, `node --test`): router, markdown, validation, API client;
   asset 200s and no-inline check; optional headless E2E.
6. **Spec conformance** (`scripts/api-spec-test.sh`): runs the official Postman collection with
   newman when installed, and prints a loud explicit SKIP otherwise.

Single command for everything runnable by cargo: `cargo test` (integration tests included);
frontend tests: `node --test frontend-tests/*.test.mjs`.

---

## 10. Deployment

- `Dockerfile`: stage 1 `rust:1-alpine` (musl target, dependency-cached first layer) builds the
  fully static binary and creates the explicit non-root group/user (`addgroup` before
  `adduser`, uid/gid 10001); stage 2 is `scratch` (the musl binary needs no libc), running as
  that numeric user; `ENTRYPOINT ["/app/realworld"]`; the `HEALTHCHECK` probes the API through
  the binary itself (`/app/realworld --healthcheck`, a one-shot `GET /api/health` over a raw
  socket) without invoking a shell — possible precisely because the image has none.
- `docker-compose.yml`: `read_only: true` root filesystem with a tmpfs `/tmp`, `cap_drop:
  [ALL]`, shell-free healthcheck, `deploy.resources.limits` (cpus + memory),
  a named volume mounted only at the database path, `JWT_SECRET` from `.env`.
  (`security_opt: no-new-privileges` is spec-required and kept as a commented line:
  on AppArmor-enforcing hosts Docker blocks exec of *any* image binary under it —
  verified with the stock `alpine` image too — so it is a one-line toggle per host;
  the hardening otherwise stands.)
- `.env.example` documents every variable and shows how to generate a real secret with
  `openssl rand -hex 32`; the server refuses missing, short or placeholder `JWT_SECRET` values
  at startup.

---

## 11. Implementation order

1. Skeleton: config, server, routing, error mapping, migrations, SQLite pragmas.
2. Auth: argon2, JWT, user endpoints, security headers, rate limiter.
3. Articles/profiles/comments/tags/favorites with the constant-query queries.
4. Static frontend: index/CSS/theme, router, pages, markdown renderer.
5. Seed, healthcheck, Dockerfile/compose.
6. Test suites (unit → integration → security → perf → frontend → newman script).
7. `scripts/smoke-test.sh`, `scripts/benchmark.sh`, `cargo tree`/`cargo audit`/`clippy
   -D warnings`/`fmt --check` cleanups, README measured numbers.

---

## 12. Status

This design is **implemented**: the crate builds with `cargo build --release`
(`#![forbid(unsafe_code)]`, no web framework, no ORM), `cargo test` runs the API/security/perf
suites against the real server, `node --test frontend-tests/*.test.mjs` covers the frontend logic, and
the container stack runs via `docker compose`. Measured results live in `README.md`.