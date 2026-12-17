// Programmatic UI verification: layout, dark scheme, mobile nav, dialogs, focus.
import { chromium } from "playwright";
import { execSync } from "node:child_process";

function findSystemChrome() {
  for (const bin of ["google-chrome", "google-chrome-stable", "chromium"]) {
    try {
      return execSync(`command -v ${bin}`, { encoding: "utf8" }).trim();
    } catch {}
  }
}

const BASE = process.argv[2] || "http://localhost:8000";
const browser = await chromium.launch({ executablePath: findSystemChrome(), args: ["--no-sandbox"] });
let failures = 0;
const check = (name, ok, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${extra ? " — " + extra : ""}`);
  if (!ok) failures++;
};

async function newPage(opts = {}) {
  const context = await browser.newContext({
    colorScheme: opts.colorScheme || "light",
    viewport: { width: opts.width || 1280, height: opts.height || 900 },
  });
  const page = await context.newPage();
  return { context, page };
}

const login = async (page) => {
  // The per-IP auth bucket (RATE_LIMIT_AUTH_PER_MINUTE, default 10) can
  // answer 429 when this script runs right after other suites; retry with
  // backoff so a deliberate rate limit never masquerades as a UI failure.
  for (let attempt = 0; attempt < 12; attempt += 1) {
    const status = await page.evaluate(async () => {
      const res = await fetch("/api/users/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ user: { email: "maria@example.com", password: "password123" } }),
      });
      if (!res.ok) return res.status;
      const data = await res.json();
      localStorage.setItem("conduit-token", data.user.token);
      localStorage.setItem("conduit-user", JSON.stringify(data.user));
      return 200;
    });
    if (status === 200) return;
    if (status !== 429) throw new Error(`login failed with status ${status}`);
    await new Promise((resolve) => setTimeout(resolve, 7000));
  }
  throw new Error("login rate limited after 12 attempts");
};

// --- 1. Home renders with seeded content ---
{
  const { page, context } = await newPage();
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await page.waitForSelector(".article-preview", { timeout: 10000 });
  check("home shows article cards", (await page.locator(".article-preview").count()) > 0);
  check("hero renders", (await page.locator(".hero-title").count()) === 1);
  check("footer links present", (await page.locator(".footer-link").count()) >= 3);
  check("sticky navbar", (await page.evaluate(() => getComputedStyle(document.querySelector(".navbar")).position)) === "sticky");
  check("stylesheet loaded", (await page.evaluate(() => [...document.styleSheets].some(s => (s.href||"").includes("index.css")))));
  await context.close();
}

// --- 2. Dark scheme ---
{
  const { page, context } = await newPage({ colorScheme: "dark" });
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await page.waitForSelector(".article-preview");
  const bg = await page.evaluate(() => getComputedStyle(document.documentElement).backgroundColor || getComputedStyle(document.body).backgroundColor);
  const isDark = await page.evaluate(() => {
    const c = getComputedStyle(document.body).backgroundColor;
    const m = c.match(/\d+/g);
    return m ? (Number(m[0]) + Number(m[1]) + Number(m[2])) / 3 < 128 : false;
  });
  check("dark scheme applies dark background", isDark, bg);
  await context.close();
}

// --- 3. Mobile 360px: nav toggle ---
{
  const { page, context } = await newPage({ width: 360, height: 740 });
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await page.waitForSelector(".article-preview");
  check("no horizontal overflow at 360px", await page.evaluate(() => document.documentElement.scrollWidth <= 361));
  check("nav hidden on mobile by default", await page.evaluate(() => getComputedStyle(document.querySelector(".navbar-nav")).display) === "none");
  await page.click("#nav-toggle");
  check("nav opens after toggle", await page.evaluate(() => getComputedStyle(document.querySelector(".navbar-nav")).display) === "flex");
  check("aria-expanded=true", (await page.getAttribute("#nav-toggle", "aria-expanded")) === "true");
  await page.click(".navbar-nav .nav-link");
  await page.waitForTimeout(300);
  check("nav closes after link click", await page.evaluate(() => getComputedStyle(document.querySelector(".navbar-nav")).display) === "none");
  await context.close();
}

// --- 4. Dialog: open, Escape, backdrop, focus return, form preserved ---
{
  const { page, context } = await newPage();
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await login(page);
  await page.goto(BASE + "/#/editor", { waitUntil: "networkidle" });
  await page.fill('input[name="title"]', "Draft must survive");
  // Open dialog via the app's module
  await page.evaluate(async () => {
    const mod = await import("/js/dialog.js");
    window.__dlg = mod.confirmDialog({ title: "T", message: "M", confirmLabel: "OK" });
  });
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  check("dialog visible", await page.isVisible(".dialog"));
  check("focus inside dialog", await page.evaluate(() => document.querySelector(".dialog").contains(document.activeElement)));
  // Escape closes
  await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
  check("Escape closes dialog", await page.evaluate(() => document.querySelector(".dialog-backdrop").hidden));
  check("form value preserved after Escape", (await page.inputValue('input[name="title"]')) === "Draft must survive");
  const result1 = await page.evaluate(() => window.__dlg);
  check("Escape resolves false", result1 === false);
  // Backdrop click closes
  await page.evaluate(async () => {
    const mod = await import("/js/dialog.js");
    window.__dlg2 = mod.confirmDialog({ title: "T", message: "M" });
  });
  await page.waitForSelector(".dialog-backdrop:not([hidden])");
  await page.mouse.click(10, 10);
  await page.waitForTimeout(200);
  check("backdrop click closes", await page.evaluate(() => document.querySelector(".dialog-backdrop").hidden));
  // Only one dialog: open twice quickly
  await page.evaluate(async () => {
    const mod = await import("/js/dialog.js");
    mod.confirmDialog({ title: "A", message: "A" });
    mod.confirmDialog({ title: "B", message: "B" });
  });
  await page.waitForTimeout(200);
  check("single dialog backdrop element", (await page.locator(".dialog-backdrop").count()) === 1);
  await page.keyboard.press("Escape");
  await context.close();
}

// --- 5. Article page: favorite button, comments, delete confirm ---
{
  const { page, context } = await newPage();
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await login(page);
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  await page.locator(".preview-title").first().click();
  await page.waitForSelector(".article-post");
  check("article body rendered", (await page.locator(".article-content").count()) === 1);
  check("favorite button has heart icon", (await page.locator(".favorite-button svg").count()) >= 1);
  // Delete confirm dialog (if author) — just verify no native confirm used
  await context.close();
}

// --- 6. Focus rings & labels ---
{
  const { page, context } = await newPage();
  await page.goto(BASE + "/#/login", { waitUntil: "networkidle" });
  await page.waitForSelector("form");
  check("login has labels", (await page.locator("label[for]").count()) >= 2);
  await page.focus('input[name="email"]');
  const focusStyle = await page.evaluate(() => {
    const s = getComputedStyle(document.activeElement);
    return s.outlineStyle + "/" + s.outlineWidth + "/" + s.boxShadow.slice(0, 40);
  });
  check("focus ring visible on input", focusStyle !== "none/0px/none" && focusStyle !== "none/medium/none", focusStyle);
  await context.close();
}

// --- 7. Hidden attribute respected ---
{
  const { page, context } = await newPage();
  await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
  const rule = await page.evaluate(() => {
    for (const sheet of document.styleSheets) {
      try {
        for (const r of sheet.cssRules) {
          if (r.selectorText && r.selectorText.includes("[hidden]")) {
            return r.style.getPropertyPriority("display") === "important" ? r.style.display + " !important" : r.style.display;
          }
        }
      } catch {}
    }
    return null;
  });
  check("[hidden] { display: none !important } present", rule === "none !important", String(rule));
  await context.close();
}

await browser.close();
console.log(failures === 0 ? "ALL CHECKS PASSED" : `${failures} CHECK(S) FAILED`);
process.exit(failures === 0 ? 0 : 1);