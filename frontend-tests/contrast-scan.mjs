// Contrast scanner: walks every page in light and dark schemes, waits for
// content, and reports any visible text node whose computed contrast against
// its effective background is below WCAG AA (4.5:1 for normal text, 3:1 for
// large text >= 18.66px bold or >= 24px). Exits non-zero on any failure.
import { chromium } from "playwright";
import { execSync } from "node:child_process";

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

const BASE = process.argv[2] || "http://localhost:8000";
const browser = await chromium.launch({ executablePath: findSystemChrome(), args: ["--no-sandbox"] });

let failures = 0;

// Runs in the page: computes the effective background behind each visible
// text element (walking up until a non-transparent background is found)
// and reports AA violations. For gradient-clipped text (color: transparent +
// background-clip: text) it evaluates every gradient stop as a candidate
// foreground, so the check reflects the worst-case pixel.
const scanScript = () => {
  const luminance = ([r, g, b]) => {
    const f = (c) => {
      c /= 255;
      return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    };
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
  };
  const parse = (value) => {
    const m = value.match(/rgba?\(([^)]+)\)/);
    if (!m) return null;
    const parts = m[1].split(",").map((p) => parseFloat(p));
    return { rgb: parts.slice(0, 3), alpha: parts.length > 3 ? parts[3] : 1 };
  };
  const parseGradientStops = (value) => {
    // linear-gradient(90deg, rgb(a) 30%, rgb(b) 70%) — extract rgb() colours.
    const stops = [];
    const re = /rgba?\(([^)]+)\)/g;
    let m;
    while ((m = re.exec(value)) !== null) {
      const parts = m[1].split(",").map((p) => parseFloat(p));
      stops.push({ rgb: parts.slice(0, 3), alpha: parts.length > 3 ? parts[3] : 1 });
    }
    return stops;
  };
  const blend = (fg, bg) => fg.rgb.map((c, i) => c * fg.alpha + bg[i] * (1 - fg.alpha));
  const contrast = (fgRgb, bgRgb) => {
    const l1 = luminance(fgRgb);
    const l2 = luminance(bgRgb);
    return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05);
  };

  const violations = [];
  const elements = document.querySelectorAll("body *");
  for (const el of elements) {
    // Only elements that directly own text.
    const ownText = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    if (!ownText) continue;
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") continue;
    const rect = el.getBoundingClientRect();
    if (rect.width === 0 || rect.height === 0) continue;

    // Effective background behind this element's text. For gradient-clipped
    // text the gradient IS the text paint, so the backdrop is whatever sits
    // behind the element (ancestors), not the gradient itself. For an element
    // whose own background is a gradient fill (buttons), the gradient is the
    // backdrop the text paints on, so use its first stop.
    const clipped = style.webkitBackgroundClip === "text" || style.backgroundClip === "text";
    let bg = null;
    const ownBg = parse(style.backgroundColor);
    if (!clipped && ownBg && ownBg.alpha >= 0.99) {
      bg = ownBg.rgb;
    }
    if (!bg && !clipped && style.backgroundImage && style.backgroundImage.includes("gradient")) {
      const stops = parseGradientStops(style.backgroundImage);
      if (stops.length > 0 && stops[0].alpha >= 0.99) bg = stops[0].rgb;
    }
    if (!bg) {
      let node = el;
      while (node && node !== document.documentElement) {
        const c = parse(getComputedStyle(node).backgroundColor);
        if (c && c.alpha >= 0.99) {
          bg = c.rgb;
          break;
        }
        node = node.parentElement;
      }
    }
    if (!bg) bg = [255, 255, 255];

    const fg = parse(style.color);
    const size = parseFloat(style.fontSize);
    const weight = parseInt(style.fontWeight, 10) || 400;
    const large = size >= 24 || (size >= 18.66 && weight >= 700);
    const required = large ? 3 : 4.5;

    // Candidate foreground colours: the computed colour, plus every gradient
    // stop when the text is gradient-clipped (color: transparent).
    const candidates = [];
    if (fg && fg.alpha > 0.01) candidates.push(fg);
    const bgImage = style.backgroundImage;
    if (clipped && bgImage && bgImage.includes("gradient")) {
      for (const stop of parseGradientStops(bgImage)) candidates.push(stop);
    }
    if (candidates.length === 0) continue;

    // Worst case across candidates; skip candidates that are transparent
    // (they render as the background, i.e. invisible by design only when
    // the gradient covers them — treated as a violation if nothing else is).
    let worst = Infinity;
    for (const cand of candidates) {
      const blended = blend(cand, bg);
      worst = Math.min(worst, contrast(blended, bg));
    }
    if (worst < required) {
      violations.push({
        text: el.textContent.trim().slice(0, 40),
        cls: el.className && el.className.baseVal === undefined ? String(el.className).slice(0, 60) : "",
        ratio: worst.toFixed(2),
        required,
      });
    }
  }
  return violations;
};

async function scan(name, { colorScheme, width = 1280, height = 900, path = "#/", action } = {}) {
  const context = await browser.newContext({ colorScheme, viewport: { width, height } });
  const page = await context.newPage();
  await page.goto(BASE + "/" + path, { waitUntil: "networkidle" });
  await page.waitForTimeout(400); // let lazy route modules and API data mount
  if (action) await action(page);
  await page.waitForTimeout(300);
  const violations = await page.evaluate(scanScript);
  if (violations.length === 0) {
    console.log(`PASS contrast ${name}`);
  } else {
    failures++;
    console.log(`FAIL contrast ${name}: ${violations.length} violation(s)`);
    for (const v of violations.slice(0, 8)) console.log(`  ${v.ratio} < ${v.required}  .${v.cls}  "${v.text}"`);
  }
  await context.close();
}

const loginAction = async (page) => {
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
    await new Promise((r) => setTimeout(r, 7000));
  }
  throw new Error("login rate limited");
};

for (const scheme of ["light", "dark"]) {
  await scan(`home-${scheme}`, { colorScheme: scheme });
  await scan(`login-${scheme}`, { colorScheme: scheme, path: "#/login" });
  await scan(`register-${scheme}`, { colorScheme: scheme, path: "#/register" });
  await scan(`profile-${scheme}`, { colorScheme: scheme, path: "#/profile/maria" });
  await scan(`signed-home-${scheme}`, { colorScheme: scheme, action: async (page) => { await loginAction(page); await page.reload({ waitUntil: "networkidle" }); } });
  await scan(`settings-${scheme}`, { colorScheme: scheme, action: async (page) => { await loginAction(page); await page.goto(BASE + "/#/settings", { waitUntil: "networkidle" }); } });
  await scan(`article-${scheme}`, { colorScheme: scheme, action: async (page) => {
    await loginAction(page);
    await page.goto(BASE + "/#/", { waitUntil: "networkidle" });
    await page.locator(".preview-title").first().click();
    await page.waitForSelector(".article-post");
  } });
  await scan(`mobile-${scheme}`, { colorScheme: scheme, width: 360, height: 740 });
}

await browser.close();
console.log(failures === 0 ? "ALL CONTRAST CHECKS PASSED" : `${failures} SCAN(S) FAILED`);
process.exit(failures === 0 ? 0 : 1);