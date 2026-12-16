/**
 * Router tests: hash pattern compilation, param extraction and the route
 * table. Run with `node --test frontend-tests/`.
 */
import test from "node:test";
import assert from "node:assert/strict";

import { compilePattern, matchRoute } from "../web/js/router.js";

test("compilePattern matches a static pattern", () => {
  const match = compilePattern("#/login");
  assert.deepEqual(match("#/login"), {});
  assert.equal(match("#/register"), null);
  assert.equal(match("#/login/extra"), null);
});

test("compilePattern extracts a single param", () => {
  const match = compilePattern("#/editor/:slug");
  assert.deepEqual(match("#/editor/my-post"), { slug: "my-post" });
  assert.deepEqual(match("#/editor/with-dash_and.dot"), { slug: "with-dash_and.dot" });
  assert.equal(match("#/editor"), null);
});

test("compilePattern extracts multiple params", () => {
  const match = compilePattern("#/profile/:username/favorites");
  assert.deepEqual(match("#/profile/maria/favorites"), { username: "maria" });
  assert.deepEqual(match("#/profile/john/favorites"), { username: "john" });
  assert.equal(match("#/profile/maria"), null);
});

test("compilePattern decodes URI components", () => {
  const match = compilePattern("#/article/:slug");
  assert.deepEqual(match("#/article/hello%20world"), { slug: "hello world" });
});

test("compilePattern exposes query-string filters as params", () => {
  const match = compilePattern("#/");
  assert.deepEqual(match("#/?tag=rust"), { tag: "rust" });
  assert.deepEqual(match("#/?page=2"), { page: "2" });
  assert.deepEqual(match("#/"), {});
});

test("matchRoute finds known routes", () => {
  const names = ["home", "login", "register", "settings", "new-article", "article", "profile", "profile-favorites"];
  const probes = {
    "home": "#/",
    "login": "#/login",
    "register": "#/register",
    "settings": "#/settings",
    "new-article": "#/editor",
    "article": "#/article/some-slug",
    "profile": "#/profile/maria",
    "profile-favorites": "#/profile/maria/favorites",
  };
  for (const [name, hash] of Object.entries(probes)) {
    assert.ok(names.includes(name));
    const route = matchRoute(hash);
    assert.ok(route, `expected a route for ${hash}`);
    assert.equal(route.name, name);
    assert.equal(typeof route.load, "function");
  }
});

test("matchRoute returns null for unknown routes", () => {
  assert.equal(matchRoute("#/totally-unknown"), null);
});