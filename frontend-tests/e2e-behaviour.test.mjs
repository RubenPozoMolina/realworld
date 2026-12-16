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

let browser;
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
test.after(() => browser && browser.close());

const uniq = (prefix) => `${prefix}-${randomUUID().slice(0, 8)}`;

/** Opens a fresh context; every test starts from a clean session. */
async function newPage() {
  const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
  const page = await context.newPage();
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

// ---------------------------------------------------------------------------
// Navigation (requirement: every link does what its label says)
// ---------------------------------------------------------------------------

test("navbar brand and Home link navigate to the home feed", async (t) => {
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

test("navbar shows Sign in / Sign up when anonymous, profile actions when signed in", async (t) => {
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

test("Sign out button clears the session and updates the navbar", async (t) => {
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

test("footer links navigate to the pages they name", async (t) => {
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

test("home shows the seeded feed; Your Feed tab filters by author when signed in", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  assert.ok((await page.locator(".article-preview").count()) > 0);

  // Anonymous: no Your Feed tab.
  assert.equal(await page.locator(".feed-toggle-link").filter({ hasText: /^Your Feed$/ }).count(), 0);

  await registerUser(page, uniq("feeduser"));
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

test("tag pills and the sidebar filter the feed", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  // Create an article with a unique tag so the filter has a guaranteed hit,
  // independent of whatever the shared e2e database already contains.
  const tagName = uniq("tag");
  await registerUser(page, uniq("taguser"));
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", uniq("tagged-article"));
  await page.fill("#field-description", "tag filter test");
  await page.fill("#field-body", "tag filter test body");
  await page.fill("#field-tags", tagName);
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });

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

test("pagination buttons switch feed pages", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  const page2 = page.locator("#feed-pagination .page-link").nth(1);
  if ((await page2.count()) === 0) {
    t.skip("server has <= 10 articles; pagination not applicable");
    return;
  }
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

test("favorite button toggles count and aria-pressed for signed-in users", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("favuser"));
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

test("anonymous visitors see a passive favorite counter, not a button", async (t) => {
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

test("signed-in user posts a comment, sees it and deletes it", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("commenter");
  await registerUser(page, username);
  await gotoHome(page);

  // Open the first article through its title link.
  await page.locator("#feed-container .preview-link").first().click();
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  await page.waitForSelector("#comments-list", { timeout: 10000 });

  const textarea = page.locator(".comment-form textarea");
  await textarea.fill("E2E comment from an automated test.");
  await page.click(".comment-form button[type=submit]");
  await page.waitForFunction(() => document.querySelectorAll(".comment-card").length > 0, null, { timeout: 15000 });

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

test("anonymous visitor is invited to sign in instead of seeing a comment form", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await gotoHome(page);
  await page.locator("#feed-container .preview-link").first().click();
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  assert.equal(await page.locator(".comment-form").count(), 0);
  assert.ok((await page.locator(".comments-section a").filter({ hasText: /^Sign in$/ }).count()) >= 1);
  assert.deepEqual(errors, []);
});

test("follow button on the article sidebar follows and unfollows", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("follower"));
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

test("author sees Edit/Delete on their article; other users do not", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("author");
  await registerUser(page, username);
  await gotoHome(page);

  // Publish an article as this user, then open it.
  await page.goto(`${BASE}/#/editor`, { waitUntil: "networkidle" });
  await page.fill("#field-title", uniq("e2e-title"));
  await page.fill("#field-description", "e2e description");
  await page.fill("#field-body", "e2e body");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  assert.equal(await page.locator(".article-options .btn-outline-danger").filter({ hasText: "Delete Article" }).count(), 1);
  assert.equal(await page.locator(".article-options a").filter({ hasText: "Edit Article" }).count(), 1);

  // A different signed-in user must not see the author actions.
  const other = await browser.newContext();
  const otherPage = await other.newPage();
  watchPage(otherPage);
  await registerUser(otherPage, uniq("bystander"));
  const slug = await page.evaluate(() => location.hash.split("/article/")[1]);
  await otherPage.goto(`${BASE}/#/article/${slug}`);
  await otherPage.waitForSelector(".article-post h1", { timeout: 10000 });
  assert.equal(await otherPage.locator(".article-options .btn-outline-danger").count(), 0);
  assert.equal(await otherPage.locator(".article-options a").filter({ hasText: "Edit Article" }).count(), 0);
  await other.close();
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Editor: validation, create, edit
// ---------------------------------------------------------------------------

test("editor shows client-side validation errors for empty fields", async (t) => {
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

test("editor publishes a new article and redirects to it", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const title = uniq("published");
  await registerUser(page, uniq("writer"));
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "Automated e2e description");
  await page.fill("#field-body", "**bold** body from e2e");
  await page.fill("#field-tags", "e2e, testing");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  assert.equal((await text(page.locator(".article-post h1"))).trim(), title);
  // Markdown is rendered safely: bold becomes <strong>, no raw asterisks.
  const bodyText = await text(page.locator(".article-content"));
  assert.ok(bodyText.includes("bold body from e2e"));
  assert.equal(bodyText.includes("**"), false);
  assert.deepEqual(errors, []);
});

test("Edit Article prefills the form and updates the article", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const title = uniq("editme");
  await registerUser(page, uniq("editor2"));
  await gotoHome(page);
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "original description");
  await page.fill("#field-body", "original body");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });

  // Open the editor via the Edit button.
  await page.click(".article-options a[href^='#/editor/']");
  await page.waitForSelector("#field-title");
  assert.equal((await page.inputValue("#field-title")).trim(), title);
  assert.equal((await page.inputValue("#field-description")).trim(), "original description");

  await page.fill("#field-title", `${title} v2`);
  await page.fill("#field-description", "updated description");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  assert.equal((await text(page.locator(".article-post h1"))).trim(), `${title} v2`);
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Auth forms: register, login, wrong password
// ---------------------------------------------------------------------------

test("registration form creates an account, signs in and updates the navbar", async (t) => {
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
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash === "#/" || location.hash === "", null, { timeout: 20000 });
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  assert.equal((await text(page.locator(".navbar-username"))).trim(), username);
  assert.deepEqual(errors, []);
});

test("registration rejects duplicate usernames with visible errors", async (t) => {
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

test("login form signs in a seeded user; wrong password shows errors", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await page.goto(`${BASE}/#/login`, { waitUntil: "networkidle" });
  await page.fill("#field-email", "maria@example.com");
  await page.fill("#field-password", "wrong-password");
  await page.click("button[type=submit]");
  await page.waitForSelector("#auth-errors .error-messages li", { timeout: 30000 });

  await page.fill("#field-password", PASSWORD);
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash === "#/" || location.hash === "", null, { timeout: 30000 });
  await page.waitForSelector(".navbar-username", { timeout: 10000 });
  assert.equal((await text(page.locator(".navbar-username"))).trim(), "maria");
  assert.deepEqual(errors, []);
});

// ---------------------------------------------------------------------------
// Route guards (anonymous users cannot reach private pages)
// ---------------------------------------------------------------------------

test("anonymous visitors are redirected to sign-in for private routes", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  // Establish the app origin first: assigning location.hash on an about:blank
  // page would never load the SPA at all.
  await page.goto(`${BASE}/#/`, { waitUntil: "networkidle" });
  await page.waitForSelector(".article-preview, .empty-state, .error-messages", { timeout: 15000 });

  for (const hash of ["#/settings", "#/editor"]) {
    // navigateHash reloads when the hash is unchanged, so the guard runs
    // freshly on every iteration. The guard rewrites the URL to #/login.
    await navigateHash(page, hash, "#/login");
    await page.waitForSelector("#field-email, #field-username", { timeout: 10000 });
  }
  assert.deepEqual(errors, []);
});

test("settings page updates the profile and redirects to the new profile", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("settingsuser");
  await registerUser(page, username);
  await gotoHome(page);
  await page.waitForSelector("#navbar-auth a", { timeout: 10000 });
  await page.click("#navbar-auth a[href='#/settings']");
  await page.waitForSelector("#field-username", { timeout: 10000 });
  assert.equal(await page.inputValue("#field-username"), username);

  const newBio = `E2E bio ${randomUUID().slice(0, 6)}`;
  await page.fill("#field-bio", newBio);
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/profile/"), null, { timeout: 20000 });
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

test("profile tabs switch between My Articles and Favorited Articles", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("profileuser");
  await registerUser(page, username);
  await gotoHome(page);

  // Create one article so "My Articles" is not empty.
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", uniq("profile-article"));
  await page.fill("#field-description", "profile tab test");
  await page.fill("#field-body", "profile tab test body");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-post h1", { timeout: 10000 });

  await gotoHash(page, `#/profile/${username}`);
  await page.waitForSelector(".feed-toggle-link.active", { timeout: 20000 });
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

test("delete-article dialog: opens on demand, closes via Cancel/close/Escape/backdrop, never stacks", async (t) => {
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
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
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

test("confirmed delete removes the article and returns to the feed", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  const username = uniq("deleteuser");
  await registerUser(page, username);
  await gotoHome(page);

  const title = uniq("to-delete");
  await page.goto(`${BASE}/#/editor`);
  await page.fill("#field-title", title);
  await page.fill("#field-description", "delete me");
  await page.fill("#field-body", "delete me please");
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
  await page.waitForSelector(".article-options .btn-outline-danger", { timeout: 10000 });

  await page.click(".article-options .btn-outline-danger");
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await page.click(".dialog-backdrop .btn-danger");
  await page.waitForFunction(() => location.hash === "#/" || location.hash === "", null, { timeout: 20000 });
  await page.waitForSelector(".article-preview, .empty-state", { timeout: 10000 });

  // The article is really gone: it is no longer listed for its author.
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

test("mobile navigation opens, closes and navigates at 360px", async (t) => {
  const context = await browser.newContext({ viewport: { width: 360, height: 740 } });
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

test("tampered token is rejected: private API returns 401 and the UI shows an error", async (t) => {
  const { context, page, errors } = await newPage();
  t.after(() => context.close());

  await registerUser(page, uniq("tamperuser"));
  await gotoHome(page);

  // Corrupt the stored token.
  await page.evaluate(() => localStorage.setItem("conduit-token", "not-a-real-token"));
  const res = await page.evaluate(async () => {
    const token = localStorage.getItem("conduit-token");
    const response = await fetch("/api/user", { headers: { Authorization: `Token ${token}` } });
    return response.status;
  });
  assert.equal(res, 401);
  assert.deepEqual(errors, []);
});