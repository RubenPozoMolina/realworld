/**
 * Shared helpers for the browser end-to-end tests (playwright + system Chrome).
 */
import { chromium } from "playwright";
import { execSync } from "node:child_process";

export const BASE = process.env.REALWORLD_BASE || "http://127.0.0.1:8000";
export const PASSWORD = "password123";

export function findSystemChrome() {
  for (const bin of ["google-chrome", "google-chrome-stable", "chromium"]) {
    try {
      return execSync(`command -v ${bin}`, { encoding: "utf8" }).trim();
    } catch {}
  }
  throw new Error("No Chrome/Chromium binary found. Install google-chrome or chromium.");
}

/** One browser for the whole file; close it in an after() hook. */
export async function launchBrowser() {
  return chromium.launch({ executablePath: findSystemChrome(), args: ["--no-sandbox"] });
}

/**
 * Collects JS errors so tests can assert "no broken code". Deliberate
 * failure paths (429 rate limits, 401/403 rejections) also log console
 * errors, so only uncaught exceptions and failed *asset* requests count.
 */
export function watchPage(page) {
  const errors = [];
  page.on("pageerror", (error) => errors.push(`pageerror: ${error.message}`));
  page.on("requestfailed", (request) => errors.push(`requestfailed: ${request.url()}`));
  return errors;
}

/** True when a console error is an expected API rejection, not broken code. */
export function isExpectedConsoleNoise(message) {
  const text = typeof message.text === "function" ? message.text() : String(message);
  return /429|401|403|422|404|Failed to load resource|net::|HTTP error|Request failed with status|Too Many Requests/i.test(text);
}

/**
 * Registers a new user through the API from inside the page context and
 * stores the session in localStorage exactly like login.js does. The caller
 * then navigates to the app, which restores the session.
 */
export async function registerAndStore(page, username) {
  // The in-page fetch must be same-origin: establish the app origin first.
  if (page.url() === "about:blank") {
    await page.goto(`${BASE}/#/`, { waitUntil: "domcontentloaded" });
  }
  let last = null;
  // The auth rate limiter (10/min per IP) can 429 back-to-back registrations;
  // retry with backoff so tests are resilient to that deliberate protection.
  for (let attempt = 0; attempt < 12; attempt += 1) {
    const result = await page.evaluate(async ({ username, password, base }) => {
      const res = await fetch(`${base}/api/users`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ user: { username, email: `${username}@example.com`, password } }),
      });
      if (!res.ok) return { ok: false, status: res.status, body: await res.text() };
      const data = await res.json();
      localStorage.setItem("conduit-token", data.user.token);
      localStorage.setItem("conduit-user", JSON.stringify(data.user));
      // Mirror what the UI does after login so the navbar/pages refresh.
      window.dispatchEvent(new CustomEvent("conduit:session-changed"));
      return { ok: true, user: data.user };
    }, { username, password: PASSWORD, base: BASE });
    if (result.ok) return result.user;
    last = result;
    if (result.status !== 429) break;
    await new Promise((resolve) => setTimeout(resolve, 7000));
  }
  throw new Error(`register failed (${last.status}): ${last.body}`);
}

/** Signs in an existing user through the UI form and waits for the redirect. */
export async function loginViaForm(page, email, password = PASSWORD) {
  await page.goto(`${BASE}/#/login`, { waitUntil: "networkidle" });
  await page.fill("#field-email", email);
  await page.fill("#field-password", password);
  await page.click("button[type=submit]");
  await page.waitForFunction(() => location.hash === "#/" || location.hash === "", null, { timeout: 15000 });
}

/** Signs in via the API directly (used to prime contexts quickly). */
export async function loginViaApi(email, password = PASSWORD) {
  const res = await fetch(`${BASE}/api/users/login`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ user: { email, password } }),
  });
  if (!res.ok) throw new Error(`login failed: ${res.status} ${await res.text()}`);
  return res.json();
}

/**
 * Opens the page and waits for the SPA to render the home feed. A 429 from
 * the per-IP rate limiter renders an error view instead of the feed, so the
 * wait is retried (with a reload) while that happens.
 */
export async function gotoHome(page) {
  for (let attempt = 0; attempt < 8; attempt += 1) {
    await page.goto(`${BASE}/#/`, { waitUntil: "networkidle" });
    try {
      await page.waitForSelector(".article-preview, .empty-state", { timeout: 15000 });
      return;
    } catch (error) {
      const body = (await page.locator("body").textContent().catch(() => "")).toLowerCase();
      const rateLimited = /too many requests|failed to fetch|network error|rate limit/.test(body);
      if (!rateLimited) throw error;
      if (attempt === 7) {
        console.error(`gotoHome: still rate limited after 8 attempts; body: ${body.slice(0, 200)}`);
        throw error;
      }
      await new Promise((resolve) => setTimeout(resolve, 7000));
    }
  }
}

/**
 * Navigates to a hash and waits until the router has settled on it. Setting
 * location.hash to the value it already holds fires no hashchange event, so
 * callers must ensure the starting state differs or force a reload. When the
 * router redirects (e.g. an anonymous-user guard sends private routes to
 * #/login), pass `until` to describe the hash that should end up in the URL.
 */
export async function navigateHash(page, hash, until) {
  const target = until || hash;
  const current = await page.evaluate(() => location.hash);
  if (current === hash) {
    await page.reload({ waitUntil: "networkidle" });
  } else {
    await page.evaluate((value) => {
      location.hash = value;
    }, hash);
  }
  await page.waitForFunction(
    (expected) => location.hash === expected || (expected === "#/" && location.hash === ""),
    target,
    { timeout: 15000 }
  );
}

/** Navigates the hash and waits for #app to be repopulated by the router. */
export async function gotoHash(page, hash) {
  await page.evaluate((value) => {
    location.hash = value;
  }, hash);
  await page.waitForFunction(() => document.querySelector("#app") && document.querySelector("#app").textContent.trim() !== "", null, { timeout: 15000 });
}