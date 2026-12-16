/**
 * Validation tests: the client-side mirror of the server rules must agree
 * with the documented limits (username 1-40, password 8-128, etc.).
 */
import test from "node:test";
import assert from "node:assert/strict";

import {
  validateUsername,
  validateEmail,
  validatePassword,
  validateTitle,
  validateDescription,
  validateBody,
  validateComment,
  validateTags,
  validateBio,
  validateImageUrl,
} from "../web/js/validation.js";

test("username rules", () => {
  assert.equal(validateUsername("maria"), null);
  assert.equal(validateUsername("a"), null);
  assert.equal(validateUsername("u".repeat(40)), null);
  assert.match(validateUsername(""), /username/);
  assert.match(validateUsername("u".repeat(41)), /username/);
  assert.match(validateUsername("has space"), /letters, digits/);
  assert.match(validateUsername("bad!"), /letters, digits/);
});

test("email rules", () => {
  assert.equal(validateEmail("maria@example.com"), null);
  assert.match(validateEmail(""), /email/);
  assert.match(validateEmail("not-an-email"), /email/);
  assert.match(validateEmail("a@b"), /email/);
});

test("password rules: 8-128 characters", () => {
  assert.equal(validatePassword("password123"), null);
  assert.equal(validatePassword("p".repeat(8)), null);
  assert.match(validatePassword("short"), /8-128/);
  assert.match(validatePassword("p".repeat(129)), /8-128/);
});

test("title rules: 1-200", () => {
  assert.equal(validateTitle("Hello"), null);
  assert.equal(validateTitle("t".repeat(200)), null);
  assert.match(validateTitle(""), /title/);
  assert.match(validateTitle("t".repeat(201)), /title/);
});

test("description rules: 1-500", () => {
  assert.equal(validateDescription("A short description"), null);
  assert.match(validateDescription(""), /description/);
  assert.match(validateDescription("d".repeat(501)), /description/);
});

test("body rules: 1-100000", () => {
  assert.equal(validateBody("Some body text"), null);
  assert.match(validateBody(""), /body/);
});

test("comment rules: 1-5000", () => {
  assert.equal(validateComment("Nice post"), null);
  assert.match(validateComment(""), /comment/);
  assert.match(validateComment("c".repeat(5001)), /comment/);
});

test("tags rules: at most 20, each 1-40", () => {
  assert.equal(validateTags(["rust", "sqlite"]), null);
  assert.equal(validateTags(Array.from({ length: 20 }, (_, i) => `tag${i}`)), null);
  assert.match(validateTags(Array.from({ length: 21 }, (_, i) => `tag${i}`)), /tags/);
  assert.match(validateTags([""]), /each tag/);
  assert.match(validateTags(["t".repeat(41)]), /each tag/);
  assert.match(validateTags("not-a-list"), /list/);
});

test("bio rules", () => {
  assert.equal(validateBio(""), null);
  assert.equal(validateBio(null), null);
  assert.match(validateBio("b".repeat(1001)), /bio/);
});

test("image URL rules: http(s) only", () => {
  assert.equal(validateImageUrl(""), null);
  assert.equal(validateImageUrl(null), null);
  assert.equal(validateImageUrl("https://example.com/a.png"), null);
  assert.equal(validateImageUrl("http://example.com/a.png"), null);
  assert.match(validateImageUrl("javascript:alert(1)"), /http or https/);
  assert.match(validateImageUrl("/relative/path.png"), /http or https/);
});