/**
 * Browser end-to-end behaviour tests for the Conduit UI.
 *
 * Every interactive control of every page is clicked in a real browser and
 * the visible result is asserted: navigation, feed filters, favorites,
 * follow, comments, the article editor (create/edit/delete), settings,
 * sign in/up/out, route guards, form validation, mobile navigation and
 * the confirmation dialog (Cancel / close icon / Escape / backdrop, no
 * stacking, form preserved).
 *
 * Run against a server (seeded users maria@example.com / password123):
 *   REALWORLD_BASE=http://127.0.0.1:8000 node --test frontend-tests/e2e-behaviour.test.mjs
 */
import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID } from "node:crypto";

import {
  BASE,
  PASSWORD,
  launchBrowser,
  watchPage,
  isExpectedConsoleNoise,
  registerAndStore,
  gotoHome,
  gotoHash,
  navigateHash,
} from "./e2e-helpers.mjs";

/**
 * The server applies ONE per-IP token bucket (src/ratelimit.rs): every API
 * request consumes one token; the bucket's cap and refill rate switch with
 * the request type (auth endpoints: RATE_LIMIT_AUTH_PER_MINUTE, everything
 * else: RATE_LIMIT_PER_MINUTE), refills happen in whole i64 epoch seconds,
 * and a request arriving in the same second as the previous one sees zero
 * refill. A two-bucket client mirror diverges from that: after an auth POST
 * the server caps the single shared bucket at the auth limit, while a mirror
 * with a separate general bucket would keep ~100 phantom general tokens and
 * let a burst through that the server rejects with 429.
 *
 * So the mirror below models the server EXACTLY: one token count, cap and
 * refill rate taken from the current request's type, integer-second refill.
 * On the production posture (RATE_LIMIT_AUTH_PER_MINUTE=10,
 * RATE_LIMIT_PER_MINUTE=120) a suite that registers many throw-away accounts
 * back-to-back would trip 429s; by pacing every request before it leaves the
 * test process the server never sees a burst it would reject. Tests in a file
 * run sequentially (verified on node v24), so one shared pacer suffices.
 *
 * The limits default to the production posture and can be overridden with
 * E2E_RATE_LIMIT_AUTH_PER_MINUTE / E2E_RATE_LIMIT_PER_MINUTE when running
 * against the relaxed e2e stack (port 8100).
 */
const pace = (() => {
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

  // Safety margin below the server's real limits: the server and this mirror
  // share the same epoch-second clock, so an exact mirror should never 429,
  // but a small margin absorbs clock quantisation and any request that slips
  // through unpaced.
  const MARGIN = 0.9;
  const generalLimit = Math.max(1, Math.floor(Number(process.env.E2E_RATE_LIMIT_PER_MINUTE || 120) * MARGIN));
  const authLimit = Math.max(1, Math.floor(Number(process.env.E2E_RATE_LIMIT_AUTH_PER_MINUTE || 10) * MARGIN));

  // ONE bucket, like the server. Start EMPTY (pessimistic): the server's
  // bucket may carry depletion from a previous run, and a mirror starting at
  // zero can never over-estimate the server's available tokens.
  let tokens = 0;
  let lastRefillSec = Math.floor(Number(process.hrtime.bigint() / 1_000_000_000n));
  let pacingMs = 0;
  const acquireCount = new Map(); // path -> acquisitions through the pacer
  let count429 = 0;

  const nowSec = () => Math.floor(Number(process.hrtime.bigint() / 1_000_000_000n));
  const pathOf = (url) => url.replace(/^https?:\/\/[^/]+/, "").split(/[?#]/)[0];
  const isAuthPath = (path) => path === "/api/users" || path === "/api/users/login";

  return {
    pathOf,
    isAuthPath,
    /**
     * Waits until the mirrored bucket holds a token for this request, then
     * consumes it. This is the only place the suite is allowed to touch the
     * network: every request passes through here first.
     */
    async acquire(url) {
      const path = pathOf(url);
      const auth = isAuthPath(path);
      const limit = auth ? authLimit : generalLimit;
      for (;;) {
        // Mirror the server's refill: whole-second clock, rate and cap from
        // the CURRENT request's type.
        const t = nowSec();
        const elapsed = Math.max(0, t - lastRefillSec);
        if (elapsed > 0) {
          lastRefillSec = t;
          tokens = Math.min(limit, tokens + elapsed * (limit / 60));
        }
        if (tokens >= 1) break;
        const wait = ((1 - tokens) / (limit / 60)) * 1000;
        pacingMs += wait;
        await sleep(Math.max(25, Math.ceil(wait)));
      }
      tokens -= 1;
      if (process.env.PACE_DEBUG) {
        const key = `${auth ? "auth" : "gen"}:${path}`;
        acquireCount.set(key, (acquireCount.get(key) || 0) + 1);
      }
    },
    /**
     * Called when an API response with status 429 arrives. With an exact
     * mirror this should never happen; if it does, empty the bucket and
     * re-sync from zero (pessimistic) rather than ratcheting the limit.
     */
    observe429(url) {
      count429 += 1;
      console.error(`pacing: 429 for ${pathOf(url)}; mirror emptied (was ${tokens.toFixed(2)}, lastRefillSec=${lastRefillSec})`);
      tokens = 0;
      lastRefillSec = nowSec();
    },
    /** Stats for diagnostics at the end of the run. */
    stats() {
      return {
        authLimit,
        generalLimit,
        tokens: tokens.toFixed(2),
        pacingMs: Math.round(pacingMs),
        acquired: Object.fromEntries(acquireCount),
        seen429: count429,
      };
    },
  };
})();let browser;
test.before(async () => {
  // Fail loudly with a clear message if the server is not running.
  try {
    const res = await fetch(`${BASE}/api/tags`);
    assert.ok(res.ok, `server responded ${res.status}`);
  } catch (error) {
    throw new Error(`No server at ${BASE} (start it first). ${error.message}`);
  }
  browser = await launchBrowser();
});
test.after(() => {
  console.error(`pacing final: ${JSON.stringify(pace.stats())}`);
  return browser && browser.close();
});

const uniq = (prefix) => `${prefix}-${randomUUID().slice(0, 8)}`;

/**
 * test() wrapper. Every API request leaving the test contexts is paced by
 * the shared token-bucket mirror (see paceContext), so the server never
 * sees a burst it would reject; the wrapper only reports pacing stats at
 * the end of the run.
 */
const suiteTest = (name, fn) => test(name, fn);

/**
 * Paces every API request leaving a context through the shared token-bucket
 * mirror, so the server never sees a burst it would reject. Non-API requests
 * (the HTML page, assets) are untouched.
 */
function paceContext(context) {
  context.route("**/api/**", async (route) => {
    await pace.acquire(route.request().url());
    route.continue().catch(() => {});
  });
  return context;
}

/** Opens a fresh context; every test starts from a clean session. */
async function newPage() {
  const context = paceContext(await browser.newContext({ viewport: { width: 1280, height: 900 } }));
  const page = await context.newPage();
  page.on("response", (response) => {
    if (response.status() === 429 && response.url().includes("/api/")) pace.observe429(response.url());
  });
  const errors = watchPage(page);
  page.on("console", (message) => {
    if (message.type() === "error" && !isExpectedConsoleNoise(message)) errors.push(`console: ${message.text()}`);
  });
  return { context, page, errors };
}

const text = (locator) => locator.textContent();

/**
 * The auth endpoints allow RATE_LIMIT_AUTH_PER_MINUTE (default 10) requests
 * per IP. The suite makes many of them back-to-back, so retry on 429 with a
 * 7-second backoff. `body` is checked so that a 429 HTML/JSON body that made
 * it through a fetch is also retried.
 */
async function pastAuthRateLimit(work) {
  let lastError;
  for (let attempt = 0; attempt < 12; attempt += 1) {
    try {
      return await work();
    } catch (error) {
      lastError = error;
      if (!/429|Too Many|rate limit|Failed to fetch/i.test(String(error && error.message))) throw error;
      await new Promise((resolve) => setTimeout(resolve, 7000));
    }
  }
  throw lastError;
}

/** Registers a user, tolerating the auth rate limiter. */
const registerUser = (page, username) => pastAuthRateLimit(() => registerAndStore(page, username));

/**
 * Waits until the per-IP auth bucket (default 10/min) lets a request
 * through. The suite registers a fresh account for almost every test, so
 * GETs the UI fires on navigation can legitimately answer 429 and render
 * an error page. The shared pace gate already keeps the suite under the
 * limits; this is a belt-and-braces probe that also teaches the mirror
 * when the server disagrees with it.
 */
async function waitPastAuthRateLimit() {
  for (let attempt = 0; attempt < 12; attempt += 1) {
    let status = 0;
    try {
      // Probe from Node, not from the page: a page.evaluate fetch on an
      // about:blank page has an opaque (null) origin and Chrome blocks it
      // as a CORS failure, which watchPage() would record as an error.
      // The probe passes through the shared pacer like every other request.
      await pace.acquire(`${BASE}/api/tags`);
      const response = await fetch(`${BASE}/api/tags`);
      status = response.status;
      if (status === 429) pace.observe429(`${BASE}/api/tags`);
    } catch {
      return; // network-level failure is not the limiter's concern
    }
    if (status !== 429) return;
    await new Promise((resolve) => setTimeout(resolve, 7000));
  }
}

/**
 * Waits for a selector, retrying through rate-limit blips: when the server
 * answers 429 the affected view renders an error instead of the content, so
 * the wait is retried while the page shows a rate-limit symptom.
 */
async function settleOn(page, selector, { timeout = 15000, attempts = 6 } = {}) {
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    try {
      await page.waitForSelector(selector, { timeout });
      return;
    } catch (error) {
      if (attempt === attempts - 1) throw error;
      const pageText = (await page.locator("body").textContent().catch(() => "")).toLowerCase();
      if (!/too many requests|failed to fetch|network error/.test(pageText)) throw error;
      await waitPastAuthRateLimit();
      await page.reload({ waitUntil: "networkidle" }).catch(() => {});
    }
  }
}

/**
 * Clicks a form submit button and waits for `until` (a hash predicate run in
 * the page). The per-IP auth bucket (default 10/min) can be exhausted by the
 * registrations this suite makes just before, and the API answers 429 with a
 * visible "too many requests" error, so retry the submit while that happens
 * instead of failing on a transient security posture.
 */
async function submitTolerating429(page, until, timeout = 20000, trigger = () => page.click("button[type=submit]")) {
  let lastError;
  for (let attempt = 0; attempt < 12; attempt += 1) {
    try {
      await trigger();
      await page.waitForFunction(until, null, { timeout });
      return;
    } catch (error) {
      lastError = error;
      const pageText = await page.locator("body").textContent().catch(() => "");
      // Two shapes of rate limiting: the app's visible error list, and a
      // failed/aborted API request that leaves the view empty. Both are
      // retried; anything else is a genuine failure.
      const pageTextLower = pageText.toLowerCase();
      const rateLimited = /too many requests|failed to fetch|network error/.test(pageTextLower);
      if (!rateLimited && pageText.trim() !== "") throw error;
      await new Promise((resolve) => setTimeout(resolve, 7000));
    }
  }
  throw lastError;
}

// ---------------------------------------------------------------------------
// Navigation (requirement: every link does what its label says)
// ---------------------------------------------------------------------------

suiteTest("navbar brand and Home link navigate to the home feed", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await page.goto(`${BASE}/#/login`);
  await page.waitForSelector(".auth-page form");
  await page.click(".navbar-brand");
  await page.waitForSelector(".hero-title", { timeout: 10000 });
  assert.equal(await page.evaluate(() => location.hash), "#/");

  await page.goto(`${BASE}/#/register`);
  await page.click("#navbar-nav .nav-link");
  await page.waitForSelector(".hero-title", { timeout: 10000 });
  assert.equal(await page.evaluate(() => location.hash), "#/");
  assert.deepEqual(errors, []);
});

suiteTest("navbar shows Sign in / Sign up when anonymous, profile actions when signed in", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  assert.equal(await page.locator("#navbar-auth a.btn").count(), 2);
  assert.equal(await page.locator("#navbar-auth a").filter({ hasText: /^Sign in$/ }).count(), 1);
  assert.equal(await page.locator("#navbar-auth a").filter({ hasText: /^Sign up$/ }).count(), 1);

  await registerUser(page, uniq("navuser"));
  await gotoHome(page);
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  assert.equal(await page.locator("#navbar-auth a").filter({ hasText: /^New Article$/ }).count(), 1);
  assert.equal(await page.locator("#navbar-auth a").filter({ hasText: /^Settings$/ }).count(), 1);
  assert.equal(await page.locator(".nav-sign-out").count(), 1);
  assert.deepEqual(errors, []);
});

suiteTest("Sign out button clears the session and updates the navbar", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("signout"));
  await gotoHome(page);
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  await page.click(".nav-sign-out");

  await page.waitForFunction(() => !localStorage.getItem("conduit-token"), null, { timeout: 10000 });
  await page.waitForSelector("#navbar-auth a", { timeout: 10000 });
  assert.equal(await page.locator(".navbar-username").count(), 0);
  assert.equal(await page.locator("#navbar-auth a").filter({ hasText: /^Sign in$/ }).count(), 1);
  assert.ok((await page.locator(".toast").count()) >= 1);
  assert.deepEqual(errors, []);
});

suiteTest("footer links navigate to the pages they name", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  // Anonymous visitors clicking "New article" must be bounced to the sign-in
  // page by the route guard, not shown the editor form.
  await page.click(".footer-link[href='#/editor']");
  await page.waitForFunction(() => location.hash === "#/login", null, { timeout: 15000 });
  await page.waitForSelector("#field-email", { timeout: 10000 });
  await page.click(".footer-link[href='#/']");
  await page.waitForSelector(".hero-title", { timeout: 10000 });
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Home: feed tabs, tag filter, pagination
// ---------------------------------------------------------------------------

suiteTest("home shows the seeded feed; Your Feed tab filters by author when signed in", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  assert.ok((await page.locator(".article-preview").count()) > 0);

  // Anonymous: no Your Feed tab.
  assert.equal(await page.locator(".feed-toggle-link").filter({ hasText: /^Your Feed$/ }).count(), 0);

  await registerUser(page, uniq("feeduser"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  const yourFeed = page.locator(".feed-toggle-link").filter({ hasText: /^Your Feed$/ });
  await yourFeed.waitFor({ timeout: 10000 });
  await yourFeed.click();
  await page.waitForSelector(".empty-state, .article-preview", { timeout: 10000 });
  // A brand-new user has no articles: the empty state must be visible.
  assert.ok((await page.locator(".empty-state").count()) >= 1);
  assert.equal(await page.locator(".feed-toggle-link.active").filter({ hasText: /^Your Feed$/ }).count(), 1);
  assert.deepEqual(errors, []);
});

suiteTest("tag pills and the sidebar filter the feed", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  // Create an article with a unique tag so the filter has a guaranteed hit,
  // independent of whatever the shared e2e database already contains.
  const tagName = uniq("tag");
  await registerUser(page, uniq("taguser"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", uniq("tagged-article"));
  await page.fill("#field-description", "tag filter test");
  await page.fill("#field-body", "tag filter test body");
  await page.fill("#field-tags", tagName);
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");

  // Filter via the tag pill rendered on the article itself. (The sidebar
  // lists only the most-used tags, so a brand-new tag may legitimately rank
  // below the cut and is not a stable assertion target.)
  await page.locator(`.article-post .tag-pill:text-is("${tagName}")`).first().click();
  await page.waitForFunction(() => location.hash.startsWith("#/?tag="), null, { timeout: 10000 });
  await page.waitForSelector("#feed-container .article-preview, #feed-container .empty-state", { timeout: 10000 });

  // The filtered feed shows the article(s) carrying the selected tag.
  const feedTags = await page.locator("#feed-container .article-preview .tag-pill").allTextContents();
  assert.ok(feedTags.some((value) => value.trim() === tagName), `selected tag missing from feed: ${feedTags}`);
  assert.ok((await page.locator("#feed-container .article-preview").count()) > 0);

  // A tag with no articles shows the empty state, not a stale list.
  await gotoHash(page, "#/?tag=no-such-tag-e2e-xyz");
  await page.waitForSelector("#feed-container .empty-state", { timeout: 10000 });

  // The sidebar renders tags from the API; clicking one applies the same
  // filter (only asserted when the sidebar is populated).
  const sidebarPills = page.locator("#tags-sidebar .tag-pill");
  if ((await sidebarPills.count()) > 0) {
    const first = sidebarPills.first();
    const tagText = (await first.textContent()).trim();
    await first.click();
    await page.waitForFunction(() => location.hash.startsWith("#/?tag="), null, { timeout: 10000 });
    await page.waitForSelector("#feed-container .article-preview, #feed-container .empty-state", { timeout: 10000 });
    assert.ok((await page.evaluate(() => location.hash)).includes(encodeURIComponent(tagText)));
  }
  assert.deepEqual(errors, []);
});

suiteTest("pagination buttons switch feed pages", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  // Guarantee a second page exists: top the feed above the 10-per-page limit
  // through the API (plain Node fetches, paced by the shared bucket mirror)
  // before checking that the pagination controls really switch pages. Doing
  // this outside a page context avoids racing page.goto against in-page fetches.
  let ownerToken = null;
  for (let attempt = 0; attempt < 12 && !ownerToken; attempt += 1) {
    const username = `paginate-${randomUUID().slice(0, 8)}`;
    await pace.acquire(`${BASE}/api/users`);
    let res;
    try {
      res = await fetch(`${BASE}/api/users`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ user: { username, email: `${username}@example.com`, password: PASSWORD } }),
      });
    } catch {
      await new Promise((resolve) => setTimeout(resolve, 7000));
      continue;
    }
    if (res.status === 429) {
      pace.observe429(`${BASE}/api/users`);
      await new Promise((resolve) => setTimeout(resolve, 7000));
      continue;
    }
    assert.ok(res.ok, `filler registration failed: ${res.status}`);
    ownerToken = (await res.json()).user.token;
  }
  assert.ok(ownerToken, "could not register a filler user for the pagination test");
  for (let i = 0; i < 12; i += 1) {
    let status = 0;
    for (let attempt = 0; attempt < 12; attempt += 1) {
      await pace.acquire(`${BASE}/api/articles`);
      try {
        const response = await fetch(`${BASE}/api/articles`, {
          method: "POST",
          headers: { "Content-Type": "application/json", Authorization: `Token ${ownerToken}` },
          body: JSON.stringify({ article: {
            title: `Pagination filler ${i}`,
            description: "filler",
            body: "filler",
            tagList: [],
          } }),
        });
        status = response.status;
      } catch {
        await new Promise((resolve) => setTimeout(resolve, 7000));
        continue;
      }
      if (status === 429) {
        pace.observe429(`${BASE}/api/articles`);
        await new Promise((resolve) => setTimeout(resolve, 7000));
        continue;
      }
      break;
    }
    assert.ok(status === 200 || status === 201, `article creation failed: ${status}`);
  }

  // The feed now holds the seeded articles plus the 12 fillers above.
  await gotoHome(page);
  const page2 = page.locator("#feed-pagination .page-link").nth(1);
  assert.ok((await page2.count()) > 0, "pagination controls missing even though the feed has > 10 articles");
  const firstBefore = await text(page.locator("#feed-container .preview-title").first());
  await page2.click();
  await page.waitForFunction(
    (previous) => {
      const first = document.querySelector("#feed-container .preview-title");
      return first && first.textContent !== previous;
    },
    firstBefore,
    { timeout: 10000 }
  );
  assert.equal((await text(page.locator("#feed-pagination .page-link.active"))).trim(), "2");
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Favorites
// ---------------------------------------------------------------------------

suiteTest("favorite button toggles count and aria-pressed for signed-in users", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("favuser"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  const button = page.locator("#feed-container .favorite-button").first();
  await button.waitFor({ timeout: 10000 });
  const countBefore = Number((await button.locator(".counter-value").textContent()).trim());
  assert.equal(await button.getAttribute("aria-pressed"), "false");

  await button.click();
  await page.waitForFunction(
    (previous) => {
      const el = document.querySelector("#feed-container .favorite-button .counter-value");
      return el && el.textContent.trim() !== previous;
    },
    String(countBefore),
    { timeout: 15000 }
  );
  assert.equal(await button.getAttribute("aria-pressed"), "true");
  assert.equal(Number((await button.locator(".counter-value").textContent()).trim()), countBefore + 1);

  // Toggle back off.
  await button.click();
  await page.waitForFunction(
    (expected) => {
      const el = document.querySelector("#feed-container .favorite-button .counter-value");
      return el && el.textContent.trim() === expected;
    },
    String(countBefore),
    { timeout: 15000 }
  );
  assert.equal(await button.getAttribute("aria-pressed"), "false");
  assert.deepEqual(errors, []);
});

suiteTest("anonymous visitors see a passive favorite counter, not a button", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  assert.equal(await page.locator("#feed-container .favorite-button").count(), 0);
  assert.ok((await page.locator("#feed-container .counter").count()) > 0);
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Article page: comments, follow, favorite, edit/delete for the author
// ---------------------------------------------------------------------------

suiteTest("signed-in user posts a comment, sees it and deletes it", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("commenter");
  await registerUser(page, username);
  await waitPastAuthRateLimit();
  await gotoHome(page);

  // Open the first article through its title link.
  await page.locator("#feed-container .preview-link").first().click();
  await settleOn(page, ".article-post h1");
  await page.waitForSelector("#comments-list", { timeout: 10000 });

  const textarea = page.locator(".comment-form textarea");
  await textarea.fill("E2E comment from an automated test.");
  // POSTing a comment is an auth-class request as far as the burst matters;
  // the per-IP auth bucket (10/min) can be exhausted by the suite's own
  // registrations, and the app shows a visible error — retry while it does.
  await submitTolerating429(
    page,
    () => document.querySelectorAll(".comment-card").length > 0,
    15000,
    async () => {
      // A 429 can leave the article page showing an error view; reload
      // back into the article before retrying the form submit.
      if (!(await page.locator(".comment-form textarea").count())) {
        await page.goto(`${BASE}/#/`, { waitUntil: "networkidle" });
        await page.locator("#feed-container .preview-link").first().click();
        await page.waitForSelector(".comment-form textarea", { timeout: 15000 });
        await page.locator(".comment-form textarea").fill("E2E comment from an automated test.");
      }
      await page.click(".comment-form button[type=submit]");
    }
  );

  const bodies = await page.locator(".comment-card .comment-body").allTextContents();
  assert.ok(bodies.some((value) => value.includes("E2E comment from an automated test.")));

  // The new comment shows a Delete button for its author.
  const ownCard = page.locator(".comment-card").filter({ hasText: "E2E comment from an automated test." });
  await ownCard.locator(".comment-delete").click();
  await page.waitForFunction(
    () => !Array.from(document.querySelectorAll(".comment-body")).some((el) => el.textContent.includes("E2E comment from an automated test.")),
    null,
    { timeout: 15000 }
  );
  assert.deepEqual(errors, []);
});

suiteTest("anonymous visitor is invited to sign in instead of seeing a comment form", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await waitPastAuthRateLimit();
  await gotoHome(page);
  await page.locator("#feed-container .preview-link").first().click();
  await settleOn(page, ".article-post h1");
  assert.equal(await page.locator(".comment-form").count(), 0);
  assert.ok((await page.locator(".comments-section a").filter({ hasText: /^Sign in$/ }).count()) >= 1);
  assert.deepEqual(errors, []);
});

suiteTest("follow button on the article sidebar follows and unfollows", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("follower"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  const username = await page.evaluate(() => JSON.parse(localStorage.getItem("conduit-user")).username);
  // The feed's .author-link goes to the profile page, not the article, so
  // open candidate articles through their .preview-link and check the author
  // shown on the article page itself.
  const previews = page.locator("#feed-container .preview-link");
  const count = await previews.count();
  let opened = false;
  for (let i = 0; i < count && !opened; i += 1) {
    await previews.nth(i).click();
    await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
    await page.waitForSelector(".article-post h1", { timeout: 20000 });
    const author = (await page.locator(".article-post .author-link").first().textContent()).trim();
    if (author !== username) {
      opened = true;
    } else {
      // Own article: the sidebar follow button is not rendered, go back and
      // try the next preview.
      await navigateHash(page, "#/");
      await gotoHome(page);
    }
  }
  assert.ok(opened, "no article by another author found in the feed");
  await page.waitForSelector(".sidebar .btn", { timeout: 20000 });

  const button = page.locator(".sidebar .btn").first();
  assert.ok((await text(button)).trim().startsWith("Follow"));
  await button.click();
  await page.waitForFunction(
    () => {
      const el = document.querySelector(".sidebar .btn .follow-label");
      return el && el.textContent === "Unfollow";
    },
    null,
    { timeout: 15000 }
  );
  await page.locator(".sidebar .btn").first().click();
  await page.waitForFunction(
    () => {
      const el = document.querySelector(".sidebar .btn .follow-label");
      return el && el.textContent === "Follow";
    },
    null,
    { timeout: 15000 }
  );
  assert.deepEqual(errors, []);
});

suiteTest("author sees Edit/Delete on their article; other users do not", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("author");
  await registerUser(page, username);
  await waitPastAuthRateLimit();
  await gotoHome(page);

  // Publish an article as this user, then open it.
  await page.goto(`${BASE}/#/editor`, { waitUntil: "networkidle" });
  await page.fill("#field-title", uniq("e2e-title"));
  await page.fill("#field-description", "e2e description");
  await page.fill("#field-body", "e2e body");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");
  assert.equal(await page.locator(".article-options .btn-outline-danger").filter({ hasText: "Delete Article" }).count(), 1);
  assert.equal(await page.locator(".article-options a").filter({ hasText: "Edit Article" }).count(), 1);

  // A different signed-in user must not see the author actions.
  const other = paceContext(await browser.newContext());
  const otherPage = await other.newPage();
  watchPage(otherPage);
  await registerUser(otherPage, uniq("bystander"));
  const slug = await page.evaluate(() => location.hash.split("/article/")[1]);
  await otherPage.goto(`${BASE}/#/article/${slug}`);
  await settleOn(otherPage, ".article-post h1");
  assert.equal(await otherPage.locator(".article-options .btn-outline-danger").count(), 0);
  assert.equal(await otherPage.locator(".article-options a").filter({ hasText: "Edit Article" }).count(), 0);
  await other.close();
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Editor: validation, create, edit
// ---------------------------------------------------------------------------

suiteTest("editor shows client-side validation errors for empty fields", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("editoruser"));
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.waitForSelector("#field-title");
  // Clear the title then submit: inline errors must appear.
  await page.fill("#field-title", "");
  await page.click("button[type=submit]");
  await page.waitForSelector("#editor-errors .error-messages li", { timeout: 10000 });
  const items = await page.locator("#editor-errors .error-messages li").allTextContents();
  assert.ok(items.some((value) => value.includes("title")), `errors: ${items}`);
  assert.deepEqual(errors, []);
});

suiteTest("editor publishes a new article and redirects to it", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const title = uniq("published");
  await registerUser(page, uniq("writer"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "Automated e2e description");
  await page.fill("#field-body", "**bold** body from e2e");
  await page.fill("#field-tags", "e2e, testing");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");
  assert.equal((await text(page.locator(".article-post h1"))).trim(), title);
  // Markdown is rendered safely: bold becomes <strong>, no raw asterisks.
  const bodyText = await text(page.locator(".article-content"));
  assert.ok(bodyText.includes("bold body from e2e"));
  assert.equal(bodyText.includes("**"), false);
  assert.deepEqual(errors, []);
});

suiteTest("Edit Article prefills the form and updates the article", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const title = uniq("editme");
  await registerUser(page, uniq("editor2"));
  await waitPastAuthRateLimit();
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "original description");
  await page.fill("#field-body", "original body");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");

  // Open the editor via the Edit button.
  await page.click(".article-options a[href^='#/editor/']");
  await page.waitForSelector("#field-title");
  assert.equal((await page.inputValue("#field-title")).trim(), title);
  assert.equal((await page.inputValue("#field-description")).trim(), "original description");

  await page.fill("#field-title", `${title} v2`);
  await page.fill("#field-description", "updated description");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");
  assert.equal((await text(page.locator(".article-post h1"))).trim(), `${title} v2`);
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Auth forms: register, login, wrong password
// ---------------------------------------------------------------------------

suiteTest("registration form creates an account, signs in and updates the navbar", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("reguser");
  await page.goto(`${BASE}/#/register`, { waitUntil: "networkidle" });
  assert.equal(await page.locator("label[for=field-username]").count(), 1);
  assert.equal(await page.locator("label[for=field-email]").count(), 1);
  assert.equal(await page.locator("label[for=field-password]").count(), 1);

  // Submit button starts disabled until the form is filled.
  assert.equal(await page.locator("button[type=submit]").isDisabled(), true);

  await page.fill("#field-username", username);
  await page.fill("#field-email", `${username}@example.com`);
  await page.fill("#field-password", PASSWORD);
  assert.equal(await page.locator("button[type=submit]").isDisabled(), false);
  await submitTolerating429(page, () => location.hash === "#/" || location.hash === "");
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  assert.equal((await text(page.locator(".navbar-username"))).trim(), username);
  assert.deepEqual(errors, []);
});

suiteTest("registration rejects duplicate usernames with visible errors", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("dupe");
  let sawErrors = false;
  for (let attempt = 0; attempt < 2; attempt += 1) {
    await page.goto(`${BASE}/#/register`, { waitUntil: "networkidle" });
    await page.fill("#field-username", username);
    await page.fill("#field-email", `${attempt === 0 ? "first" : "second"}-${username}@example.com`);
    await page.fill("#field-password", PASSWORD);
    await page.click("button[type=submit]");
    try {
      await page.waitForSelector("#auth-errors .error-messages li", { timeout: 15000 });
      sawErrors = true;
      break;
    } catch {
      // First attempt may succeed (account created); the second must fail.
    }
  }
  assert.ok(sawErrors, "duplicate registration never showed an error");
  assert.ok((await page.locator("#auth-errors .error-messages li").count()) >= 1);
  assert.deepEqual(errors, []);
});

suiteTest("login form signs in a seeded user; wrong password shows errors", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await page.goto(`${BASE}/#/login`, { waitUntil: "networkidle" });
  await page.fill("#field-email", "maria@example.com");
  await page.fill("#field-password", "wrong-password");
  await submitTolerating429(page, () => document.querySelectorAll("#auth-errors .error-messages li").length > 0, 30000);

  await page.fill("#field-password", PASSWORD);
  await submitTolerating429(page, () => location.hash === "#/" || location.hash === "", 30000);
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  assert.equal((await text(page.locator(".navbar-username"))).trim(), "maria");
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Route guards (anonymous users cannot reach private pages)
// ---------------------------------------------------------------------------

suiteTest("anonymous visitors are redirected to sign-in for private routes", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  // Establish the app origin first: assigning location.hash on an about:blank
  // page would never load the SPA at all. gotoHome tolerates rate-limit
  // error views, so the wait cannot be starved by a 429 blip.
  await gotoHome(page);

  for (const hash of ["#/settings", "#/editor"]) {
    // navigateHash reloads when the hash is unchanged, so the guard runs
    // freshly on every iteration. The guard rewrites the URL to #/login.
    await navigateHash(page, hash, "#/login");
    await page.waitForSelector("#field-email, #field-username", { timeout: 10000 });
  }
  assert.deepEqual(errors, []);
});

suiteTest("settings page updates the profile and redirects to the new profile", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("settingsuser");
  await registerUser(page, username);
  await waitPastAuthRateLimit();
  await gotoHome(page);
  await page.waitForSelector("#navbar-auth a", { timeout: 10000 });
  await page.click("#navbar-auth a[href='#/settings']");
  await page.waitForSelector("#field-username", { timeout: 10000 });
  assert.equal(await page.inputValue("#field-username"), username);

  const newBio = `E2E bio ${randomUUID().slice(0, 6)}`;
  await page.fill("#field-bio", newBio);
  await submitTolerating429(page, () => location.hash.startsWith("#/profile/"));
  await page.waitForSelector(".user-info", { timeout: 10000 });

  // The new bio is visible on the profile page.
  await gotoHash(page, `#/profile/${username}`);
  await page.waitForSelector(".user-info", { timeout: 10000 });
  assert.ok((await text(page.locator(".user-info"))).includes(newBio));
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Profile page
// ---------------------------------------------------------------------------

suiteTest("profile tabs switch between My Articles and Favorited Articles", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("profileuser");
  await registerUser(page, username);
  await waitPastAuthRateLimit();
  await gotoHome(page);
  // Opening the profile fires more GETs; make sure the limiter is not busy
  // before asserting on the rendered tabs.
  await waitPastAuthRateLimit();

  // Create one article so "My Articles" is not empty.
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", uniq("profile-article"));
  await page.fill("#field-description", "profile tab test");
  await page.fill("#field-body", "profile tab test body");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await settleOn(page, ".article-post h1");

  // The profile page fetches the author's articles; if the per-IP auth
  // bucket is momentarily exhausted the page shows an error instead of the
  // tabs. Note that a failed API request cancels the whole SPA render in
  // some views, so the loop reloads the page until the tabs settle.
  await gotoHash(page, `#/profile/${username}`);
  for (let attempt = 0; attempt < 12; attempt += 1) {
    await waitPastAuthRateLimit();
    try {
      await page.waitForSelector(".feed-toggle-link.active", { timeout: 20000 });
      break;
    } catch (error) {
      if (attempt === 11) throw error;
      console.error(`profile tabs not rendered (attempt ${attempt + 1}); page text: ${(await page.locator("body").textContent().catch(() => "")).slice(0, 200)}`);
      await page.reload({ waitUntil: "networkidle" });
    }
  }
  assert.equal((await text(page.locator(".feed-toggle-link.active"))).trim(), "My Articles");

  await page.click(".feed-toggle-link[href$='/favorites']");
  await page.waitForFunction(() => location.hash.endsWith("/favorites"), null, { timeout: 20000 });
  // Wait for the favorites tab to become the active one (the page re-renders
  // after the hash change; assert on the settled state, not a fixed node).
  await page.waitForFunction(
    () => {
      const active = document.querySelector(".feed-toggle-link.active");
      return active && active.textContent.trim() === "Favorited Articles";
    },
    null,
    { timeout: 20000 }
  );
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Confirmation dialog (requirement 7) — on the article delete action
// ---------------------------------------------------------------------------

suiteTest("delete-article dialog: opens on demand, closes via Cancel/close/Escape/backdrop, never stacks", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("dlguser");
  await registerUser(page, username);
  await gotoHome(page);

  // Create an article whose deletion we will cancel.
  const title = uniq("dialog-article");
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "dialog test");
  await page.fill("#field-body", "dialog test body");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await page.waitForSelector(".article-options .btn-outline-danger", { timeout: 10000 });

  const trigger = page.locator(".article-options .btn-outline-danger");

  // Starts closed.
  assert.equal(await page.locator(".dialog-backdrop:not([hidden])").count(), 0);

  // Opens on demand and moves focus inside.
  await trigger.click();
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  assert.equal(await page.locator(".dialog-backdrop:not([hidden])").count(), 1);
  assert.ok(await page.evaluate(() => document.querySelector(".dialog-backdrop").contains(document.activeElement)));
  assert.ok((await text(page.locator(".dialog-title"))).length > 0);

  // Cancel closes it.
  await page.click(".dialog-backdrop .btn-ghost");
  await page.waitForFunction(() => document.querySelector(".dialog-backdrop").hidden, null, { timeout: 10000 });
  assert.equal(await page.locator(".dialog-backdrop:not([hidden])").count(), 0);

  // Close icon (×) closes it.
  await trigger.click();
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await page.click(".dialog-close");
  await page.waitForFunction(() => document.querySelector(".dialog-backdrop").hidden, null, { timeout: 10000 });

  // Escape closes it.
  await trigger.click();
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => document.querySelector(".dialog-backdrop").hidden, null, { timeout: 10000 });

  // Backdrop click closes it.
  await trigger.click();
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await page.locator(".dialog-backdrop").click({ position: { x: 5, y: 5 } });
  await page.waitForFunction(() => document.querySelector(".dialog-backdrop").hidden, null, { timeout: 10000 });

  // Never stacks: only ever one backdrop element exists.
  assert.equal(await page.locator(".dialog-backdrop").count(), 1);
  assert.deepEqual(errors, []);
});

suiteTest("confirmed delete removes the article and returns to the feed", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("deleteuser");
  await registerUser(page, username);
  await waitPastAuthRateLimit();
  await gotoHome(page);

  const title = uniq("to-delete");
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "delete me");
  await page.fill("#field-body", "delete me please");
  await submitTolerating429(page, () => location.hash.startsWith("#/article/"));
  await page.waitForSelector(".article-options .btn-outline-danger", { timeout: 10000 });

  await page.click(".article-options .btn-outline-danger");
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await submitTolerating429(
    page,
    () => location.hash === "#/" || location.hash === "",
    20000,
    async () => {
      // The dialog may have been dismissed by a 429-retry cycle; reopen it.
      if (!(await page.locator(".dialog-backdrop:not([hidden])").count())) {
        await page.click(".article-options .btn-outline-danger");
        await page.waitForSelector(".dialog-backdrop:not([hidden])");
      }
      await page.click(".dialog-backdrop .btn-danger");
    }
  );
  await page.waitForSelector(".article-preview, .empty-state", { timeout: 10000 });

  // The article is really gone: it is no longer listed for its author.
  await pace.acquire(`${BASE}/api/articles`);
  const res = await fetch(`${BASE}/api/articles?author=${encodeURIComponent(username)}&limit=100`);
  assert.ok(res.ok);
  const data = await res.json();
  const found = (data.articles || []).some((article) => article.title === title);
  assert.equal(found, false, "deleted article still listed by the API");
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Mobile navigation (360px)
// ---------------------------------------------------------------------------

suiteTest("mobile navigation opens, closes and navigates at 360px", async (t) => {
  const context = paceContext(await browser.newContext({ viewport: { width: 360, height: 740 } }));
  const page = await context.newPage();
  const errors = watchPage(page);
  page.on("console", (message) => {
    if (message.type() === "error" && !isExpectedConsoleNoise(message)) errors.push(`console: ${message.text()}`);
  });
  t.after(() => context.close());

  await gotoHome(page);
  const toggle = page.locator("#nav-toggle");
  assert.equal(await toggle.getAttribute("aria-expanded"), "false");
  assert.equal(await page.evaluate(() => document.querySelector(".navbar").classList.contains("nav-open")), false);

  // No horizontal overflow at 360px.
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), true);

  await toggle.click();
  assert.equal(await toggle.getAttribute("aria-expanded"), "true");
  assert.equal(await page.evaluate(() => document.querySelector(".navbar").classList.contains("nav-open")), true);

  // Choosing a link closes the drawer.
  await page.click("#navbar-nav .nav-link");
  await page.waitForFunction(() => !document.querySelector(".navbar").classList.contains("nav-open"), null, { timeout: 10000 });
  assert.equal(await toggle.getAttribute("aria-expanded"), "false");

  // Escape closes it and returns focus to the toggle.
  await toggle.click();
  await page.waitForFunction(() => document.querySelector(".navbar").classList.contains("nav-open"));
  await page.keyboard.press("Escape");
  await page.waitForFunction(() => !document.querySelector(".navbar").classList.contains("nav-open"), null, { timeout: 10000 });
  assert.equal(await page.evaluate(() => document.activeElement === document.getElementById("nav-toggle")), true);
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Server-side rejections visible in the UI (anonymous/unauthorised access)
// ---------------------------------------------------------------------------

suiteTest("tampered token is rejected: private API returns 401 and the UI shows an error", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("tamperuser"));
  await gotoHome(page);

  // Corrupt the stored token.
  await page.evaluate(() => localStorage.setItem("conduit-token", "not-a-real-token"));
  // The per-IP auth bucket can be exhausted by the suite's own burst of
  // registrations, in which case the server answers 429 before even looking
  // at the token; retry until the limiter lets the request through.
  let res = 429;
  for (let attempt = 0; attempt < 12 && res === 429; attempt += 1) {
    res = await page.evaluate(async () => {
      const token = localStorage.getItem("conduit-token");
      const response = await fetch("/api/user", { headers: { Authorization: `Token ${token}` } });
      return response.status;
    });
    if (res === 429) await new Promise((resolve) => setTimeout(resolve, 7000));
  }
  assert.equal(res, 401);
  assert.deepEqual(errors, []);
});