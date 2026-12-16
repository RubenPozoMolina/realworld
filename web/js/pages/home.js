/**
 * home.js — home page: global feed / your feed / tag filter, tags sidebar,
 * pagination of 10 articles per page.
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages } from "../dom.js";
import { articlePreview } from "./shared.js";

const PAGE_SIZE = 10;

let currentTab = "global"; // global | your | tag
let currentTag = null;
let currentPage = 1;

export async function render(container, params) {
  if (params && params.tag) {
    currentTab = "tag";
    currentTag = params.tag;
    currentPage = 1;
  } else if (currentTab === "tag" && !params) {
    currentTab = "global";
    currentTag = null;
  }
  renderShell(container);
  await loadFeed(container);
}

function renderShell(container) {
  const hero = h("section", { class: "hero", "aria-labelledby": "hero-title" }, [
    h("div", { class: "hero-inner container" }, [
      h("div", { class: "hero-copy" }, [
        h("h1", { id: "hero-title", class: "hero-title", text: "Where good ideas connect." }),
        h("p", { class: "hero-subtitle", text: "Conduit is a place to share your knowledge: publish articles, follow writers you trust and build your reading list." }),
        h("div", { class: "hero-actions" }, [
          h("a", { class: "btn btn-lg btn-primary", href: Session.current() ? "#/editor" : "#/register" }, [
            Session.current() ? "Write an article" : "Create an account",
          ]),
          h("a", { class: "btn btn-lg btn-ghost hero-ghost", href: "#/login" }, ["Sign in"]),
        ]),
      ]),
      h("div", { class: "hero-art", "aria-hidden": "true" }, [heroArt()]),
    ]),
  ]);

  const toggles = h("div", { class: "feed-toggle" }, [
    h("div", { class: "nav-links", role: "tablist", "aria-label": "Feed selection" }, [
      tabLink("Global Feed", "global"),
      ...(Session.current() ? [tabLink("Your Feed", "your")] : []),
    ]),
  ]);

  const tagsSidebar = h("div", { class: "sidebar" }, [
    h("p", { text: "Popular Tags", class: "sidebar-label" }),
    h("div", { class: "tag-list", id: "tags-sidebar" }, [
      h("span", { class: "loading-state", text: "Loading tags…" }),
    ]),
  ]);

  const feedColumn = h("div", { class: "col-md-9" }, [
    toggles,
    h("div", { id: "feed-container" }, [
      h("div", { class: "loading-state", text: "Loading articles…" }),
    ]),
    h("div", { class: "pagination", id: "feed-pagination" }),
  ]);

  mount(container, [
    hero,
    h("div", { class: "page" }, [
      h("div", { class: "row" }, [feedColumn, h("div", { class: "col-md-3" }, [tagsSidebar])]),
    ]),
  ]);

  loadTagsSidebar();
}

/** Decorative illustration built entirely with the DOM API (no innerHTML). */
function heroArt() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 320 240");
  svg.setAttribute("class", "hero-illustration");
  svg.setAttribute("focusable", "false");
  const defs = document.createElementNS("http://www.w3.org/2000/svg", "defs");
  const gradient = document.createElementNS("http://www.w3.org/2000/svg", "linearGradient");
  gradient.setAttribute("id", "hero-grad");
  gradient.setAttribute("x1", "0");
  gradient.setAttribute("y1", "0");
  gradient.setAttribute("x2", "1");
  gradient.setAttribute("y2", "1");
  for (const [offset, color] of [["0", "var(--brand)"], ["1", "var(--brand-strong)"]]) {
    const stop = document.createElementNS("http://www.w3.org/2000/svg", "stop");
    stop.setAttribute("offset", offset);
    stop.setAttribute("stop-color", color);
    gradient.appendChild(stop);
  }
  defs.appendChild(gradient);
  svg.appendChild(defs);
  const shapes = [
    ["rect", { x: 20, y: 30, width: 280, height: 180, rx: 18, fill: "var(--surface)", stroke: "var(--border)" }],
    ["rect", { x: 44, y: 58, width: 120, height: 12, rx: 6, fill: "url(#hero-grad)" }],
    ["rect", { x: 44, y: 82, width: 232, height: 8, rx: 4, fill: "var(--border)" }],
    ["rect", { x: 44, y: 98, width: 200, height: 8, rx: 4, fill: "var(--border)" }],
    ["rect", { x: 44, y: 114, width: 216, height: 8, rx: 4, fill: "var(--border)" }],
    ["circle", { cx: 268, cy: 48, r: 10, fill: "var(--brand)" }],
    ["rect", { x: 44, y: 146, width: 72, height: 22, rx: 11, fill: "var(--brand-soft)" }],
    ["rect", { x: 124, y: 146, width: 72, height: 22, rx: 11, fill: "var(--brand-soft)" }],
    ["rect", { x: 204, y: 146, width: 72, height: 22, rx: 11, fill: "var(--brand-soft)" }],
  ];
  for (const [tag, attrs] of shapes) {
    const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [name, value] of Object.entries(attrs)) element.setAttribute(name, value);
    svg.appendChild(element);
  }
  return svg;
}

function tabLink(label, tab) {
  const link = h("button", {
    type: "button",
    class: `feed-toggle-link${currentTab === tab ? " active" : ""}`,
    role: "tab",
    "aria-selected": currentTab === tab ? "true" : "false",
    onclick: () => {
      currentTab = tab;
      currentPage = 1;
      location.hash = "#/";
      // Re-render shell to update toggle state, then feed.
      const app = document.getElementById("app");
      renderShell(app);
      loadFeed(app);
    },
  }, [label]);
  return link;
}

async function loadTagsSidebar() {
  try {
    const data = await api.tags();
    const target = document.getElementById("tags-sidebar");
    if (!target) return;
    const tags = (Array.isArray(data) ? data : []).slice(0, 12);
    if (tags.length === 0) {
      mount(target, [h("p", { class: "empty-state", text: "No tags yet." })]);
      return;
    }
    mount(
      target,
      tags.map((tag) =>
        h("a", {
          class: "tag-pill tag-default",
          href: `#/?tag=${encodeURIComponent(tag)}`,
          text: tag,
        })
      )
    );
  } catch {
    const target = document.getElementById("tags-sidebar");
    if (target) mount(target, [h("p", { class: "empty-state", text: "Could not load tags." })]);
  }
}

async function loadFeed(container) {
  const feedContainer = document.getElementById("feed-container");
  const paginationContainer = document.getElementById("feed-pagination");
  if (!feedContainer) return;

  const filters = { limit: PAGE_SIZE, offset: (currentPage - 1) * PAGE_SIZE };
  if (currentTab === "your") filters.author = Session.current()?.username;
  if (currentTab === "tag") filters.tag = currentTag;

  try {
    const data = await api.listArticles(filters);
    const articles = data.articles || [];
    const total = data.articlesCount || 0;

    if (articles.length === 0) {
      mount(feedContainer, [
        h("div", { class: "empty-state", text: emptyMessage() }),
      ]);
    } else {
      mount(
        feedContainer,
        articles.map((article) => articlePreview(article, !!Session.current()))
      );
    }
    renderPagination(paginationContainer, total);
  } catch (error) {
    mount(feedContainer, [errorMessages(errorList(error))]);
  }
}

function emptyMessage() {
  if (currentTab === "your") return "You are not following anyone yet or have no articles.";
  if (currentTab === "tag") return `No articles tagged "${currentTag}".`;
  return "No articles are here... yet.";
}

function renderPagination(container, total) {
  if (!container) return;
  const pages = Math.ceil(total / PAGE_SIZE);
  if (pages <= 1) {
    mount(container, []);
    return;
  }
  const links = [];
  for (let page = 1; page <= pages; page += 1) {
    links.push(
      h("button", {
        type: "button",
        class: `page-link${page === currentPage ? " active" : ""}`,
        "aria-current": page === currentPage ? "page" : null,
        onclick: () => {
          currentPage = page;
          const app = document.getElementById("app");
          loadFeed(app);
        },
      }, [String(page)])
    );
  }
  mount(container, links);
}