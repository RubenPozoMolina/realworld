/**
 * dialog.js — one accessible confirmation dialog shared by the whole SPA.
 *
 * Guarantees:
 *  - only one dialog is ever open (the singleton element is reused);
 *  - it closes on Cancel, on the close icon, on Escape and on a backdrop
 *    click, resolving its promise with false; confirming resolves true;
 *  - focus moves into the dialog when it opens and back to the element
 *    that opened it when it closes;
 *  - focus is trapped while open (Tab cycles inside the dialog);
 *  - it never touches the rest of the page, so any form underneath it
 *    survives cancel/confirm untouched.
 */

const dialogState = {
  element: null,
  resolve: null,
  opener: null,
};

/** Ensures the singleton dialog exists in the document. */
function ensureDialog() {
  if (dialogState.element) return dialogState.element;

  const backdrop = document.createElement("div");
  backdrop.className = "dialog-backdrop";
  backdrop.hidden = true;

  const modal = document.createElement("div");
  modal.className = "dialog";
  modal.setAttribute("role", "dialog");
  modal.setAttribute("aria-modal", "true");
  modal.setAttribute("aria-labelledby", "dialog-title");
  modal.setAttribute("aria-describedby", "dialog-message");

  const heading = document.createElement("h2");
  heading.className = "dialog-title";
  heading.id = "dialog-title";

  const message = document.createElement("p");
  message.className = "dialog-message";
  message.id = "dialog-message";

  const closeButton = document.createElement("button");
  closeButton.type = "button";
  closeButton.className = "dialog-close";
  closeButton.setAttribute("aria-label", "Close dialog");
  closeButton.appendChild(closeIcon());

  const actions = document.createElement("div");
  actions.className = "dialog-actions";
  const confirmButton = document.createElement("button");
  confirmButton.type = "button";
  confirmButton.className = "btn btn-danger";
  const cancelButton = document.createElement("button");
  cancelButton.type = "button";
  cancelButton.className = "btn btn-ghost";
  actions.append(cancelButton, confirmButton);

  const header = document.createElement("div");
  header.className = "dialog-header";
  header.append(heading, closeButton);
  modal.append(header, message, actions);
  backdrop.appendChild(modal);
  document.body.appendChild(backdrop);

  backdrop.addEventListener("click", (event) => {
    if (event.target === backdrop) close(false);
  });
  closeButton.addEventListener("click", () => close(false));
  cancelButton.addEventListener("click", () => close(false));
  confirmButton.addEventListener("click", () => close(true));
  document.addEventListener("keydown", onKeyDown);

  dialogState.element = backdrop;
  dialogState.confirmButton = confirmButton;
  dialogState.cancelButton = cancelButton;
  return backdrop;
}

/** Simple × close icon built with the DOM API. */
function closeIcon() {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("width", "14");
  svg.setAttribute("height", "14");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute(
    "d",
    "M3.2 2.2a.75.75 0 0 0-1 1L5.9 7l-3.7 3.7a.75.75 0 1 0 1 1.1L7 8.1l3.7 3.7a.75.75 0 0 0 1-1L8.1 7l3.7-3.7a.75.75 0 1 0-1-1L7 5.9 3.2 2.2z"
  );
  path.setAttribute("fill", "currentColor");
  svg.appendChild(path);
  return svg;
}

/** Keeps Tab focus inside the dialog while it is open. */
function onKeyDown(event) {
  if (!dialogState.element || dialogState.element.hidden) return;
  if (event.key === "Escape") {
    event.preventDefault();
    close(false);
    return;
  }
  if (event.key !== "Tab") return;
  const focusable = dialogState.element.querySelectorAll(
    "button, [href], input, select, textarea, [tabindex]:not([tabindex='-1'])"
  );
  if (focusable.length === 0) return;
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  if (event.shiftKey && document.activeElement === first) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

/** Resolves the pending promise and hides the dialog. */
function close(result) {
  const { element, resolve, opener } = dialogState;
  if (!element || element.hidden) return;
  element.hidden = true;
  document.body.classList.remove("dialog-open");
  const pending = dialogState.resolve;
  dialogState.resolve = null;
  dialogState.opener = null;
  if (pending) pending(result);
  if (opener && document.contains(opener)) opener.focus();
}

/**
 * Shows the confirmation dialog and resolves true when confirmed, false
 * when cancelled (Escape, backdrop, Cancel or close icon).
 */
export function confirmDialog({ title, message, confirmLabel = "Confirm", cancelLabel = "Cancel", danger = true }) {
  const backdrop = ensureDialog();
  backdrop.querySelector(".dialog-title").textContent = title;
  backdrop.querySelector(".dialog-message").textContent = message;
  dialogState.confirmButton.textContent = confirmLabel;
  dialogState.confirmButton.className = danger ? "btn btn-danger" : "btn btn-primary";
  dialogState.cancelButton.textContent = cancelLabel;
  dialogState.opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  dialogState.resolve = null;

  backdrop.hidden = false;
  document.body.classList.add("dialog-open");
  dialogState.confirmButton.focus();

  return new Promise((resolve) => {
    dialogState.resolve = resolve;
  });
}