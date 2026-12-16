/**
 * Asset hygiene tests: the served SPA shell must not contain inline scripts
 * or inline styles, must load external CSS/JS, and must expose the markup
 * hooks the app expects (#app, #navbar-auth). Also checks that no frontend
 * module uses innerHTML.
 */
import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const WEB_DIR = new URL("../web", import.meta.url).pathname;
const html = readFileSync(join(WEB_DIR, "index.html"), "utf8");

function walkJs(dir) {
  const files = [];
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    if (statSync(full).isDirectory()) files.push(...walkJs(full));
    else if (entry.endsWith(".js")) files.push(full);
  }
  return files;
}

test("index.html has no inline scripts", () => {
  assert.ok(!/<script(?![^>]*\bsrc=)[^>]*>/i.test(html), "inline <script> found");
});

test("index.html has no inline style attributes", () => {
  assert.ok(!/\bstyle\s*=\s*"/i.test(html), "inline style attribute found");
});

test("index.html links external CSS and loads the app module", () => {
  assert.match(html, /<link[^>]+href="\/css\/index\.css"/);
  assert.match(html, /<script[^>]+type="module"[^>]+src="\/js\/app\.js"/);
});

test("index.html exposes the mount points used by app.js", () => {
  assert.match(html, /id="app"/);
  assert.match(html, /id="navbar-auth"/);
  assert.match(html, /lang="en"/);
});

test("no frontend module uses innerHTML or document.write", () => {
  const offenders = [];
  for (const file of walkJs(join(WEB_DIR, "js"))) {
    const source = readFileSync(file, "utf8");
    if (/\.innerHTML\s*=/.test(source) || /document\.write/.test(source)) offenders.push(file);
  }
  assert.deepEqual(offenders, [], `innerHTML used in: ${offenders.join(", ")}`);
});

test("CSS defines a design token palette via custom properties", () => {
  const css = readFileSync(join(WEB_DIR, "css", "index.css"), "utf8");
  assert.match(css, /--[a-z-]+\s*:/, "no CSS custom properties found");
  assert.ok((css.match(/--[a-z-]+\s*:/g) || []).length >= 5, "too few design tokens");
});