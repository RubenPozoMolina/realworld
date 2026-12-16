/**
 * dom.js — small DOM helpers. All API data reaches the DOM through
 * textContent and attribute setters; innerHTML is never used with data.
 */

/** Creates an element with optional attributes and children. */
export function h(tag, attrs = {}, children = []) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attrs)) {
    if (value === undefined || value === null || value === false) continue;
    if (name === "class") element.className = value;
    else if (name === "text") element.textContent = value;
    else if (name.startsWith("on") && typeof value === "function") {
      element.addEventListener(name.slice(2).toLowerCase(), value);
    } else if (name === "dataset") {
      for (const [key, val] of Object.entries(value)) element.dataset[key] = val;
    } else {
      element.setAttribute(name, value === true ? "" : String(value));
    }
  }
  const list = Array.isArray(children) ? children : [children];
  for (const child of list) {
    if (child === null || child === undefined || child === false) continue;
    element.appendChild(typeof child === "string" ? document.createTextNode(child) : child);
  }
  return element;
}

/** Renders an error list (server validation errors) as .error-messages. */
export function errorMessages(lines) {
  const container = h("div", { class: "error-messages", role: "alert" });
  const list = h("ul");
  for (const line of lines) {
    list.appendChild(h("li", { text: line }));
  }
  container.appendChild(list);
  return container;
}

/** Renders an avatar image, validating the URL scheme before use. */
export function avatar(user, sizeClass = "user-avatar") {
  if (user && user.image && isSafeImage(user.image)) {
    return h("img", { class: sizeClass, src: user.image, alt: "", loading: "lazy" });
  }
  return h("div", { class: `${sizeClass} fallback-image`, "aria-hidden": "true" });
}

/** True only for http(s) image URLs. Blocks javascript:, data: with scripts, etc. */
export function isSafeImage(url) {
  if (typeof url !== "string") return false;
  const lowered = url.trim().toLowerCase();
  return lowered.startsWith("https://") || lowered.startsWith("http://");
}

/** Builds a "posted by X on DATE" info line. */
export function authorInfo(user, dateText) {
  const link = h("a", { class: "author-link", href: `#/profile/${encodeURIComponent(user.username)}` });
  link.appendChild(h("span", { text: user.username }));
  const info = h("div", { class: "info" });
  info.appendChild(avatar(user, "user-avatar"));
  info.appendChild(link);
  if (dateText) info.appendChild(h("span", { class: "date", text: dateText }));
  return info;
}

/** Formats an ISO timestamp for display; pure function. */
export function formatDate(iso) {
  if (!iso) return "";
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return date.toDateString();
}

/** Clears a container and appends children in one layout pass. */
export function mount(container, children) {
  const fragment = document.createDocumentFragment();
  for (const child of children) {
    if (child) fragment.appendChild(child);
  }
  container.textContent = "";
  container.appendChild(fragment);
}