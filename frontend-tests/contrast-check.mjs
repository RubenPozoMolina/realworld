// Contrast check: compute AA ratios for key text colors in both schemes.
import { chromium } from "playwright";
import { execSync } from "node:child_process";

function findSystemChrome() {
  for (const bin of ["google-chrome", "google-chrome-stable", "chromium"]) {
    try {
      return execSync(`command -v ${bin}`, { encoding: "utf8" }).trim();
    } catch {}
  }
}

const browser = await chromium.launch({ executablePath: findSystemChrome(), args: ["--no-sandbox"] });

const lum = (cssColor) => {
  let nums;
  if (cssColor.startsWith("#")) {
    const hex = cssColor.slice(1);
    nums = [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
  } else {
    nums = cssColor.match(/[\d.]+/g);
  }
  if (!nums) return 0;
  const [r, g, b] = nums.slice(0, 3).map(Number).map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
const ratio = (a, b) => {
  const [l1, l2] = [lum(a), lum(b)].sort((x, y) => y - x);
  return (l1 + 0.05) / (l2 + 0.05);
};

for (const scheme of ["light", "dark"]) {
  const ctx = await browser.newContext({ colorScheme: scheme, viewport: { width: 1280, height: 900 } });
  const page = await ctx.newPage();
  await page.goto("http://localhost:8000/#/", { waitUntil: "networkidle" });
  await page.waitForSelector(".article-preview");
  const colors = await page.evaluate(() => {
    const cs = getComputedStyle(document.documentElement);
    const get = (n) => cs.getPropertyValue(n).trim();
    return {
      text: get("--text"),
      muted: get("--text-muted"),
      faint: get("--text-faint"),
      surface: get("--surface"),
      bg: get("--bg"),
      brandStrong: get("--brand-strong"),
      danger: get("--danger"),
    };
  });
  console.log(
    scheme,
    "text/surface:", ratio(colors.text, colors.surface).toFixed(2),
    "muted/surface:", ratio(colors.muted, colors.surface).toFixed(2),
    "faint/surface:", ratio(colors.faint, colors.surface).toFixed(2),
    "brandStrong/surface:", ratio(colors.brandStrong, colors.surface).toFixed(2),
    "danger/surface:", ratio(colors.danger, colors.surface).toFixed(2)
  );
  await ctx.close();
}
await browser.close();