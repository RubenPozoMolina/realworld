// Screenshot review script using Playwright (chromium).
// Usage: node frontend-tests/screenshots.mjs [baseUrl]
import { chromium } from "playwright";
import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const OUT = join(dirname(fileURLToPath(import.meta.url)), "..", "shots");
mkdirSync(OUT, { recursive: true });
const BASE = process.argv[2] || "http://localhost:8000";

/** Logs in as the seeded user; retries through auth rate limits (429). */
async function login(page) {
  for (let attempt = 0; attempt < 10; attempt += 1) {
    const ok = await page.evaluate(async () => {
      const res = await fetch("/api/users/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ user: { email: "maria@example.com", password: "password123" } }),
      });
      if (!res.ok) return false;
      const data = await res.json();
      localStorage.setItem("conduit-token", data.user.token);
      localStorage.setItem("conduit-user", JSON.stringify(data.user));
      return true;
    });
    if (ok) return;
    await new Promise((r) => setTimeout(r, 7000));
  }
  throw new Error("login failed after retries (rate limited?)");
}

import { execSync } from "node:child_process";

// Use the Chromium already installed on this machine (playwright browsers
// may be a different revision than the npm package expects).
function findSystemChrome() {
  for (const bin of ["google-chrome", "google-chrome-stable", "chromium"]) {
    try {
      return execSync(`command -v ${bin}`, { encoding: "utf8" }).trim();
    } catch {
      /* try next */
    }
  }
  return undefined;
}

const browser = await chromium.launch({
  args: ["--no-sandbox"],
  executablePath: findSystemChrome(),
});

async function shot(name, { colorScheme = "light", width = 1280, height = 900, url = BASE + "/#/", action, fullPage = false }) {
  const context = await browser.newContext({ colorScheme, viewport: { width, height } });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  await page.goto(url, { waitUntil: "networkidle" });
  if (action) await action(page);
  await page.screenshot({ path: join(OUT, `${name}.png`), fullPage });
  console.log("OK", name, errors.length ? `CONSOLE ERRORS: ${errors.join(" | ")}` : "");
  await context.close();
}

// 1. Home (light)
await shot("01-home-light", { url: BASE + "/#/" });
// 2. Home (dark)
await shot("02-home-dark", { colorScheme: "dark", url: BASE + "/#/" });
// 3. Home mobile 360px
await shot("03-home-mobile", { width: 360, height: 740, url: BASE + "/#/" });
// 4. Login
await shot("04-login", { url: BASE + "/#/login" });
// 5. Register
await shot("05-register", { url: BASE + "/#/register" });

// 6. Signed-in home: log in as seeded user via UI
await shot("06-home-signed-in", {
  url: BASE + "/#/",
  action: async (page) => {
    await login(page);
    await page.reload({ waitUntil: "networkidle" });
  },
});

// 7. Article page (signed in)
await shot("07-article", {
  url: BASE + "/#/",
  action: async (page) => {
    await login(page);
    await page.reload({ waitUntil: "networkidle" });
    await page.locator(".preview-title").first().click();
    await page.waitForSelector(".article-post");
  },
});

// 8. Profile page
await shot("08-profile", {
  url: BASE + "/#/profile/maria",
});

// 9. Editor page (signed in)
await shot("09-editor", {
  url: BASE + "/#/",
  action: async (page) => {
    await login(page);
    await page.goto(BASE + "/#/editor", { waitUntil: "networkidle" });
  },
});

// 10. Dialog over editor form (confirm must not lose the form)
await shot("10-dialog", {
  url: BASE + "/#/",
  action: async (page) => {
    await login(page);
    await page.goto(BASE + "/#/editor", { waitUntil: "networkidle" });
    // Fill the form, then open the dialog programmatically to prove the
    // form underneath survives.
    await page.fill('input[name="title"]', "Keep me");
    await page.evaluate(async () => {
      const mod = await import("/js/dialog.js");
      window.__dialogResult = mod.confirmDialog({
        title: "Delete article",
        message: "Delete this article? This cannot be undone.",
        confirmLabel: "Delete",
      });
    });
    await page.waitForSelector(".dialog-backdrop:not([hidden])");
  },
});

// 11. Mobile nav open
await shot("11-mobile-nav", {
  width: 360,
  height: 740,
  url: BASE + "/#/",
  action: async (page) => {
    await page.click("#nav-toggle");
  },
});

await browser.close();
console.log("done");