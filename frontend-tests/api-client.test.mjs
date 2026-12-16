/**
 * API client tests: exercises web/js/api.js against a stubbed global fetch
 * and localStorage, verifying auth headers, error normalization and the
 * 401 -> session-clear behavior.
 */
import test from "node:test";
import assert from "node:assert/strict";

// --- Browser global stubs must exist BEFORE api.js/session.js load. ---

function makeStorageStub() {
  const store = new Map();
  return {
    getItem: (key) => (store.has(key) ? store.get(key) : null),
    setItem: (key, value) => store.set(key, String(value)),
    removeItem: (key) => store.delete(key),
  };
}

globalThis.localStorage = makeStorageStub();

let lastRequest = null;
let nextResponse = { status: 200, body: {} };

globalThis.fetch = async (url, options = {}) => {
  lastRequest = { url, options };
  return {
    status: nextResponse.status,
    ok: nextResponse.status >= 200 && nextResponse.status < 300,
    json: async () => nextResponse.body,
  };
};

const { api, ApiError, errorList } = await import("../web/js/api.js");
const { Session } = await import("../web/js/session.js");

test.beforeEach(() => {
  localStorage.removeItem("conduit-token");
  localStorage.removeItem("conduit-user");
  nextResponse = { status: 200, body: {} };
  lastRequest = null;
});

test("login posts credentials without an auth header", async () => {
  nextResponse = { status: 200, body: { user: { token: "t", username: "maria" } } };
  const data = await api.login("maria@example.com", "password123");
  assert.equal(data.user.token, "t");
  assert.equal(lastRequest.url, "/api/users/login");
  assert.equal(lastRequest.options.method, "POST");
  assert.equal(lastRequest.options.headers.Authorization, undefined);
  assert.deepEqual(JSON.parse(lastRequest.options.body), {
    user: { email: "maria@example.com", password: "password123" },
  });
});

test("authenticated requests attach the Token header", async () => {
  Session.save("token-abc", { username: "maria" });
  nextResponse = { status: 200, body: { article: {} } };
  await api.current();
  assert.equal(lastRequest.options.headers.Authorization, "Token token-abc");
});

test("401 on an authenticated request clears the session", async () => {
  Session.save("stale", { username: "maria" });
  nextResponse = { status: 401, body: { errors: {} } };
  await assert.rejects(() => api.current(), ApiError);
  assert.equal(Session.token(), null);
});

test("422 field errors are normalized into ApiError.fields", async () => {
  nextResponse = {
    status: 422,
    body: { errors: { body: { title: ["can't be blank"] }, email: ["is invalid"] } },
  };
  await assert.rejects(
    () => api.createArticle({ title: "", description: "d", body: "b" }),
    (error) => {
      assert.equal(error.status, 422);
      assert.deepEqual(error.fields.body, { title: ["can't be blank"] });
      assert.deepEqual(error.fields.email, ["is invalid"]);
      return true;
    }
  );
});

test("errorList flattens field errors into display lines", () => {
  const error = new ApiError(422, { title: ["can't be blank"], email: "is invalid" });
  const lines = errorList(error);
  assert.deepEqual(lines.sort(), ["email is invalid", "title can't be blank"]);
  assert.deepEqual(errorList(null), ["Something went wrong."]);
});

test("listArticles builds query strings from filters", async () => {
  nextResponse = { status: 200, body: { articles: [], articlesCount: 0 } };
  await api.listArticles({ tag: "rust", limit: 20, offset: 0, favorited: "" });
  const url = new URL(lastRequest.url, "http://stub.local");
  assert.equal(url.pathname, "/api/articles");
  assert.equal(url.searchParams.get("tag"), "rust");
  assert.equal(url.searchParams.get("limit"), "20");
  assert.equal(url.searchParams.get("offset"), "0");
  assert.equal(url.searchParams.get("favorited"), null, "empty filters are dropped");
});

test("slugs are URI-encoded in paths", async () => {
  nextResponse = { status: 200, body: { article: {} } };
  await api.article("has space");
  assert.match(lastRequest.url, /articles\/has%20space$/);
});