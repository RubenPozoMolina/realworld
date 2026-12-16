/**
 * icons.js — small inline SVG icons, created with the DOM API (never
 * innerHTML) so they are consistent with the rest of the frontend. Every
 * icon is decorative (aria-hidden); accessible names live in the adjacent
 * text or aria-label of the control that contains it.
 */

const SVG_NS = "http://www.w3.org/2000/svg";

const PATHS = {
  heartOutline:
    "M8 13.2l-.95-.86C3.6 9.28 1 6.9 1 4.6 1 2.9 2.3 1.6 4 1.6c1 0 2 .5 2.7 1.3L8 4.3l1.3-1.4C10 2.1 11 1.6 12 1.6c1.7 0 3 1.3 3 3 0 2.3-2.6 4.6-6 7.74L8 13.2z",
  heartFilled:
    "M8 14.35l-1.1-.98C3.1 9.85 1 7.9 1 5.5 1 3.5 2.5 2 4.5 2c1.1 0 2.2.5 3.5 1.8C9.3 2.5 10.4 2 11.5 2 13.5 2 15 3.5 15 5.5c0 2.4-2.1 4.35-5.9 7.86L8 14.35z",
  trash:
    "M5.5 5.5a.5.5 0 0 1 .5.5v6a.5.5 0 0 1-1 0v-6a.5.5 0 0 1 .5-.5zm5 0a.5.5 0 0 1 .5.5v6a.5.5 0 0 1-1 0v-6a.5.5 0 0 1 .5-.5zM9.5 2.5A1.5 1.5 0 0 0 8 1A1.5 1.5 0 0 0 6.5 2.5V3h-4a.5.5 0 0 0 0 1h.6l.7 9.3A1.5 1.5 0 0 0 5.3 14.7h5.4a1.5 1.5 0 0 0 1.5-1.4L12.9 4h.6a.5.5 0 0 0 0-1h-4v-.5z",
  pencil:
    "M11.3.9a1.6 1.6 0 0 1 2.3 0l1.5 1.5a1.6 1.6 0 0 1 0 2.3l-9 9L2 15.4l.7-4.1 8.6-9.4z",
  plus:
    "M8 2a.75.75 0 0 1 .75.75v4.5h4.5a.75.75 0 0 1 0 1.5h-4.5v4.5a.75.75 0 0 1-1.5 0v-4.5h-4.5a.75.75 0 0 1 0-1.5h4.5v-4.5A.75.75 0 0 1 8 2z",
  check: "M13.5 4.5l-7 7-3.5-3.5 1-1L6.5 9.5l6-6 1 1z",
  warning:
    "M8 1.5l7 13H1l7-13zM7.25 6v4h1.5V6h-1.5zm0 5.5v1.5h1.5v-1.5h-1.5z",
};

/** Builds an <svg> icon from the shared path table. */
function icon(name, size) {
  const svg = document.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  svg.setAttribute("class", `icon icon-${name}`);
  const path = document.createElementNS(SVG_NS, "path");
  path.setAttribute("d", PATHS[name]);
  path.setAttribute("fill", "currentColor");
  svg.appendChild(path);
  return svg;
}

/** Heart icon; filled when the article is already favorited. */
export function heartIcon(filled, size = 14) {
  return icon(filled ? "heartFilled" : "heartOutline", size);
}

/** Trash can icon (delete actions). */
export function trashIcon(size = 14) {
  return icon("trash", size);
}

/** Pencil icon (edit actions). */
export function pencilIcon(size = 14) {
  return icon("pencil", size);
}

/** Plus icon (create actions). */
export function plusIcon(size = 14) {
  return icon("plus", size);
}

/** Check icon (success feedback). */
export function checkIcon(size = 14) {
  return icon("check", size);
}

/** Warning icon (error feedback). */
export function warningIcon(size = 14) {
  return icon("warning", size);
}