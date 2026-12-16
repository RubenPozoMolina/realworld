/**
 * router.js — tiny hand-written hash router. Pure logic: no DOM globals are
 * touched by the matching functions, so it is testable under `node --test`.
 */

/** Route table: hash pattern -> page module loader. */
const ROUTES = [
  { pattern: "#/", name: "home", load: () => import("./pages/home.js") },
  { pattern: "#/login", name: "login", load: () => import("./pages/login.js") },
  { pattern: "#/register", name: "register", load: () => import("./pages/register.js") },
  { pattern: "#/settings", name: "settings", load: () => import("./pages/settings.js") },
  { pattern: "#/editor", name: "new-article", load: () => import("./pages/editor.js") },
  { pattern: "#/editor/:slug", name: "edit-article", load: () => import("./pages/editor.js") },
  { pattern: "#/article/:slug", name: "article", load: () => import("./pages/article.js") },
  { pattern: "#/profile/:username", name: "profile", load: () => import("./pages/profile.js") },
  { pattern: "#/profile/:username/favorites", name: "profile-favorites", load: () => import("./pages/profile.js") },
];

/**
 * Compiles a pattern like "#/editor/:slug" into a matcher.
 * Returns { match(hash) -> params|null }.
 */
export function compilePattern(pattern) {
  const patternParts = pattern.split("/").filter(Boolean);
  return function match(hash) {
    const full = hash || "#/";
    const queryIndex = full.indexOf("?");
    const clean = queryIndex === -1 ? full : full.slice(0, queryIndex);
    const hashParts = clean.split("/").filter(Boolean);
    if (hashParts.length !== patternParts.length) return null;
    const params = {};
    for (let i = 0; i < patternParts.length; i += 1) {
      const expected = patternParts[i];
      const actual = hashParts[i];
      if (expected.startsWith(":")) {
        params[expected.slice(1)] = decodeURIComponent(actual);
      } else if (expected !== actual) {
        return null;
      }
    }
    // Query-string filters (e.g. #/?tag=rust) become route params.
    if (queryIndex !== -1) {
      const query = new URLSearchParams(full.slice(queryIndex + 1));
      for (const [key, value] of query.entries()) {
        if (!(key in params)) params[key] = value;
      }
    }
    return params;
  };
}

/** Matches a hash against the route table. Returns { name, params, load } or null. */
export function matchRoute(hash) {
  for (const route of ROUTES) {
    const params = compilePattern(route.pattern)(hash);
    if (params) return { name: route.name, params, load: route.load };
  }
  return null;
}

/** Starts listening for hash changes; calls onRoute({name, params, load}). */
export function startRouter(onRoute) {
  const handle = () => {
    const route = matchRoute(location.hash || "#/");
    if (route) {
      onRoute(route);
    } else {
      location.hash = "#/";
    }
  };
  window.addEventListener("hashchange", handle);
  handle();
}