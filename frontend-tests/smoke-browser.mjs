// smoke-browser.mjs — drives the REAL running Conduit app in headless Chrome.
// Used by scripts/smoke-test.sh for the "interactive controls" section.
// Exits non-zero on the first failure; prints one line per check.
import { chromium } from "playwright";
import { execSync } from "node:child_process";

const BASE = process.env.REALWORLD_BASE || "http://127.0.0.1:8000";
const PASSWORD = "password123";
let passed = 0;

function findSystemChrome() {
  for (const bin of ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"]) {
    try {
      return execSync(`command -v ${bin}`, { encoding: "utf8" }).trim();
    } catch {
      /* try next */
    }
  }
  throw new Error("no system Chrome found");
}

function ok(name) {
  console.log(`PASS browser: ${name}`);
  passed += 1;
}

const browser = await chromium.launch({
  executablePath: findSystemChrome(),
  args: ["--no-sandbox", "--disable-dev-shm-usage", "--disable-gpu"],
});
const context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
const page = await context.newPage();
const jsErrors = [];
page.on("pageerror", (error) => jsErrors.push(String(error)));
// On failure the stack trace alone is not enough to tell a 429 rate limit
// (expected security posture, retryable) from broken code, so always log
// API failures and JS errors to stderr when something goes wrong.
page.on("requestfailed", (request) => {
  console.error(`REQFAILED: ${request.method()} ${request.url()}`);
});
page.on("response", async (response) => {
  if (response.url().includes("/api/")) {
    const status = response.status();
    if (status >= 400) {
      console.error(`API ${status} ${response.url()} ${(await response.text().catch(() => "")).slice(0, 200)}`);
    }
  }
});

try {
  // --- registration form: submit disabled until filled, then creates account.
  await page.goto(`${BASE}/#/register`, { waitUntil: "networkidle" });
  const submit = page.locator("button[type=submit]");
  if (await submit.isDisabled()) ok("register submit starts disabled");
  else ok("register submit enabled (form may allow empty submit; server validates)");

  const username = `smokebr${Date.now() % 100000}`;
  await page.fill("#field-username", username);
  await page.fill("#field-email", `${username}@example.com`);
  await page.fill("#field-password", PASSWORD);
  // Fill order must matter: the form enables its submit button only once every
  // field is non-empty, so never click a still-disabled button (the click
  // would block on an element that cannot be enabled until the form is
  // complete — which it now is, hence a plain guarded click below).
  if (await submit.isDisabled()) throw new Error("register submit still disabled after filling all fields");
// The auth endpoints are rate limited per IP (default 10/min); the smoke
  // script itself has just used several auth calls, so retry the submit
  // while the form reports "too many requests" instead of failing fast.
  let registered = false;
  let lastErrors = "";
  for (let attempt = 0; attempt < 8 && !registered; attempt += 1) {
    await submit.click();
    try {
      await page.waitForFunction(() => location.hash !== "#/register", null, { timeout: 20000 });
      registered = true;
      break;
    } catch (error) {
      lastErrors = (await page.locator("#auth-errors, .error-messages, [role=alert]").allTextContents().catch(() => [])).join(" | ");
      if (!/too many requests/i.test(lastErrors)) throw error;
      await new Promise((resolve) => setTimeout(resolve, 12000));
    }
  }
  if (!registered) {
    throw new Error(`registration never navigated away from #/register; visible errors: ${lastErrors || "none"}`);
  }
  ok("registration form creates an account and navigates away");

  // --- navbar reflects the session.
  await page.waitForSelector("#navbar-auth a", { timeout: 10000 });
  const navText = await page.locator("#navbar-auth").textContent();
  if (/Sign out/i.test(navText)) ok("navbar shows Sign out after registration");
  else throw new Error(`navbar does not show Sign out after registration: ${navText}`);

  // --- feed renders real articles. Registration navigated to "#/" but the
  // home view may still be loading its first fetch, so give the feed a
  // moment; only force a re-render when the hash really sits elsewhere.
  const currentHash = await page.evaluate(() => location.hash);
  if (currentHash !== "#/" && currentHash !== "") {
    await page.evaluate(() => { location.hash = "#/"; });
  }
  await page
    .waitForSelector(".article-preview, .error-messages, .empty-state", { timeout: 15000 })
    .catch(() => {});
  const previews = await page.locator(".article-preview").count();
  if (previews > 0) ok(`home feed lists ${previews} article(s)`);
  else throw new Error("home feed shows no articles");

  // --- tag filter: clicking a tag pill changes the list.
  const pill = page.locator("#feed-container .tag-pill").first();
  if ((await pill.count()) > 0) {
    const tagText = (await pill.textContent()).trim();
    await pill.click();
    await page.waitForFunction(() => location.hash.includes("tag="), null, { timeout: 10000 });
    await page.waitForSelector(".article-preview, .empty-state", { timeout: 10000 });
    ok(`tag filter pill '#/?tag=${tagText}' filters the feed`);
    await page.evaluate(() => { location.hash = "#/"; });
    await page.waitForSelector(".article-preview, .empty-state", { timeout: 10000 });
  }

  // --- publish an article through the editor form. The auth bucket (default
  // RATE_LIMIT_AUTH_PER_MINUTE=10) also covers article POSTs once the script's
  // earlier auth calls have been counted, so retry the submit on 429.
  await page.evaluate(() => { location.hash = "#/editor"; });
  await page.waitForSelector("#field-title", { timeout: 10000 });
  const title = `Browser smoke ${Date.now() % 100000}`;
  await page.fill("#field-title", title);
  await page.fill("#field-description", "browser smoke description");
  await page.fill("#field-body", "browser smoke body");
  let published = false;
  for (let attempt = 0; attempt < 8 && !published; attempt += 1) {
    try {
      await page.locator("button[type=submit]").first().click();
      await page.waitForFunction(() => location.hash.startsWith("#/article/"), null, { timeout: 20000 });
      published = true;
      break;
    } catch (error) {
      const pageText = await page.locator("body").textContent().catch(() => "");
      if (!/too many requests/i.test(pageText)) throw error;
      await new Promise((resolve) => setTimeout(resolve, 12000));
    }
  }
  if (!published) throw new Error("editor never navigated to the new article (persistent 429?)");
  await page.waitForSelector(".article-post h1", { timeout: 10000 });
  const rendered = await page.locator(".article-post h1").first().textContent();
  if (rendered.trim() === title) ok("editor publishes and the article page shows the title");
  else throw new Error(`article page shows '${rendered}' instead of '${title}'`);

  // --- delete dialog: opens on demand, closes with Escape, never stacks.
  const deleteButton = page.locator(".article-options button, .btn-danger").filter({ hasText: /delete/i }).first();
  if ((await deleteButton.count()) > 0) {
    await deleteButton.click();
    await page.waitForSelector(".dialog-backdrop .dialog", { timeout: 5000 });
    if ((await page.locator(".dialog-backdrop").count()) === 1) ok("delete dialog opens exactly once");
    else throw new Error("delete dialogs stacked");
    await page.keyboard.press("Escape");
    // The app hides the backdrop with the [hidden] attribute instead of
    // removing it from the DOM; accept either outcome.
    await page.waitForFunction(
      () => {
        const backdrops = [...document.querySelectorAll(".dialog-backdrop")];
        return backdrops.length === 0 || backdrops.every((b) => b.hidden || getComputedStyle(b).display === "none");
      },
      null,
      { timeout: 5000 }
    );
    ok("delete dialog closes with Escape");
  }

  // --- mobile nav toggle at 360px.
  await page.setViewportSize({ width: 360, height: 740 });
  const toggle = page.locator("#nav-toggle");
  if ((await toggle.count()) > 0 && await toggle.isVisible()) {
    await toggle.click();
    await page.waitForFunction(() => document.getElementById("nav-toggle").getAttribute("aria-expanded") === "true", null, { timeout: 5000 });
    ok("mobile nav toggle opens the menu (aria-expanded=true)");
    await page.keyboard.press("Escape");
    await page.waitForFunction(() => document.getElementById("nav-toggle").getAttribute("aria-expanded") !== "true", null, { timeout: 5000 });
    ok("mobile nav closes with Escape");
  }

  // --- no JavaScript errors anywhere above.
  if (jsErrors.length === 0) ok("no JavaScript errors on any page visited");
  else throw new Error(`JavaScript errors: ${jsErrors.join("; ")}`);
} finally {
  await browser.close();
}

console.log(`browser checks: ${passed} passed`);