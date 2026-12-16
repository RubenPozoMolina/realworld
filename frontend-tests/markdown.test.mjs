/**
 * Markdown renderer tests. Node has no DOM, so the tests use a tiny stub
 * document that records the element tree; the renderer itself is DOM-API
 * only (no innerHTML), which makes this straightforward.
 */
import test from "node:test";
import assert from "node:assert/strict";

import { renderMarkdown, appendInline, isSafeUrl } from "../web/js/markdown.js";

/** Minimal document stub good enough for the renderer. */
function makeDocument() {
  function createElement(tagName) {
    return {
      tagName,
      children: [],
      textContent: "",
      appendChild(child) {
        this.children.push(child);
        return child;
      },
      get textContentValue() {
        return this.children.length
          ? this.children.map((c) => c.textContentValue || c.textContent || "").join("")
          : this.textContent;
      },
    };
  }
  function createTextNode(text) {
    return { textContent: text, children: [] };
  }
  function createDocumentFragment() {
    return {
      tagName: "#fragment",
      children: [],
      appendChild(child) {
        this.children.push(child);
        return child;
      },
      get textContentValue() {
        return this.children.map((c) => c.textContentValue || c.textContent || "").join("");
      },
    };
  }
  return { createElement, createTextNode, createDocumentFragment };
}

function textOf(fragment) {
  return fragment.textContentValue;
}

test("renders headings of levels 1-3", () => {
  const document = makeDocument();
  const fragment = renderMarkdown("# Title\n\n## Subtitle\n\n### Minor", document);
  const headings = fragment.children;
  assert.equal(headings.length, 3);
  assert.equal(headings[0].tagName, "h1");
  assert.equal(headings[1].tagName, "h2");
  assert.equal(headings[2].tagName, "h3");
  assert.equal(textOf(headings[0]), "Title");
});

test("renders paragraphs, splitting on blank lines", () => {
  const document = makeDocument();
  const fragment = renderMarkdown("first para\n\nsecond para", document);
  assert.equal(fragment.children.length, 2);
  assert.equal(fragment.children[0].tagName, "p");
  assert.equal(textOf(fragment.children[0]), "first para");
});

test("renders unordered and ordered lists", () => {
  const document = makeDocument();
  const fragment = renderMarkdown("- one\n- two\n\n1. first\n2. second", document);
  const [ul, ol] = fragment.children;
  assert.equal(ul.tagName, "ul");
  assert.equal(ul.children.length, 2);
  assert.equal(ol.tagName, "ol");
  assert.equal(ol.children.length, 2);
});

test("renders fenced code blocks verbatim", () => {
  const document = makeDocument();
  const fragment = renderMarkdown("```\nfn main() {}\n```", document);
  assert.equal(fragment.children.length, 1);
  const pre = fragment.children[0];
  assert.equal(pre.tagName, "pre");
  assert.equal(pre.children[0].tagName, "code");
  assert.equal(pre.children[0].textContent, "fn main() {}");
});

test("renders blockquotes", () => {
  const document = makeDocument();
  const fragment = renderMarkdown("> quoted text", document);
  assert.equal(fragment.children[0].tagName, "blockquote");
});

test("inline: emphasis, strong and code", () => {
  const document = makeDocument();
  const container = document.createElement("p");
  appendInline(container, "**bold** and *em* and `code`", document);
  const tags = container.children.map((child) => child.tagName);
  assert.deepEqual(tags, ["strong", undefined, "em", undefined, "code"].slice(0, 5));
  assert.equal(container.children[0].tagName, "strong");
});

test("links: safe targets get rel and target, unsafe ones are inert", () => {
  const document = makeDocument();
  const safe = document.createElement("p");
  appendInline(safe, "[click](https://example.com)", document);
  const anchor = safe.children[0];
  assert.equal(anchor.tagName, "a");
  assert.equal(anchor.href, "https://example.com");
  assert.equal(anchor.rel, "noopener noreferrer nofollow");
  assert.equal(anchor.target, "_blank");

  const unsafe = document.createElement("p");
  appendInline(unsafe, "[click](javascript:alert(1))", document);
  const inert = unsafe.children[0];
  assert.equal(inert.tagName, "a");
  assert.equal(inert.href, undefined, "unsafe href must not be set");
});

test("isSafeUrl allow-lists http, https and mailto only", () => {
  assert.equal(isSafeUrl("https://example.com"), true);
  assert.equal(isSafeUrl("http://example.com"), true);
  assert.equal(isSafeUrl("mailto:a@b.c"), true);
  assert.equal(isSafeUrl("javascript:alert(1)"), false);
  assert.equal(isSafeUrl("data:text/html,x"), false);
  assert.equal(isSafeUrl(""), false);
});

test("XSS payload renders as inert text", () => {
  const document = makeDocument();
  const container = document.createElement("div");
  appendInline(container, "<script>alert(1)</script>", document);
  // The stub has no innerHTML at all; the payload must only appear as
  // inert text (a text node), never parsed into an element.
  assert.equal(container.children.length, 1);
  assert.equal(container.children[0].tagName, undefined);
  assert.match(container.children[0].textContent, /script/);
});