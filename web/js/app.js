/**
 * app.js — entry point: session restore, router bootstrap, navbar state
 * (including mobile navigation), document titles, global toast feedback.
 * Loads route modules lazily via dynamic import().
 */
import { startRouter } from "./router.js";
import { Session } from "./session.js";
import { checkIcon, warningIcon } from "./icons.js";

/** Human-readable document title per route. */
const TITLES = {
  home: "Conduit — Where good ideas connect",
  login: "Sign in · Conduit",
  register: "Sign up · Conduit",
  settings: "Settings · Conduit",
  "new-article": "New article · Conduit",
  "edit-article": "Edit article · Conduit",
  article: "Article · Conduit",
  profile: "Profile · Conduit",
  "profile-favorites": "Favorites · Conduit",
};

function renderNavbar() {
  const target = document.getElementById("navbar-auth");
  target.textContent = "";
  const session = Session.current();

  if (session) {
    const profileLink = document.createElement("a");
    profileLink.className = "nav-link navbar-profile";
    profileLink.href = `#/profile/${session.username}`;
    if (session.image) {
      const img = document.createElement("img");
      img.className = "user-avatar-small";
      img.src = session.image;
      img.alt = "";
      img.loading = "lazy";
      profileLink.appendChild(img);
    }
    const name = document.createElement("span");
    name.className = "navbar-username";
    name.textContent = session.username;
    profileLink.appendChild(name);
    target.appendChild(profileLink);

    const newArticle = document.createElement("a");
    newArticle.className = "btn btn-sm btn-outline-secondary";
    newArticle.href = "#/editor";
    newArticle.textContent = "New Article";
    target.appendChild(newArticle);

    const settings = document.createElement("a");
    settings.className = "btn btn-sm btn-ghost";
    settings.href = "#/settings";
    settings.textContent = "Settings";
    target.appendChild(settings);

    const signOut = document.createElement("button");
    signOut.type = "button";
    signOut.className = "btn btn-sm btn-ghost nav-sign-out";
    signOut.textContent = "Sign out";
    signOut.addEventListener("click", () => {
      Session.clear();
      renderNavbar();
      toast("Signed out.");
      // location.hash may already be "#/" (no hashchange event fires), so
      // refresh the current page too — e.g. favorite buttons must disappear.
      refreshCurrentRoute();
    });
    target.appendChild(signOut);
  } else {
    const signIn = document.createElement("a");
    signIn.className = "btn btn-sm btn-ghost";
    signIn.href = "#/login";
    signIn.textContent = "Sign in";
    target.appendChild(signIn);

    const signUp = document.createElement("a");
    signUp.className = "btn btn-sm btn-primary";
    signUp.href = "#/register";
    signUp.textContent = "Sign up";
    target.appendChild(signUp);
  }
}

/** Opens/closes the mobile navigation drawer. */
function setupMobileNav() {
  const toggle = document.getElementById("nav-toggle");
  const navbar = document.querySelector(".navbar");
  const nav = document.getElementById("navbar-nav");
  if (!toggle || !navbar) return;

  const setOpen = (open) => {
    navbar.classList.toggle("nav-open", open);
    toggle.setAttribute("aria-expanded", open ? "true" : "false");
  };
  setOpen(false);

  toggle.addEventListener("click", () => {
    setOpen(!navbar.classList.contains("nav-open"));
  });
  // Close the drawer whenever a navigation entry is chosen.
  nav.addEventListener("click", (event) => {
    if (event.target.closest("a, button")) setOpen(false);
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && navbar.classList.contains("nav-open")) {
      setOpen(false);
      toggle.focus();
    }
  });
}

/** Shows a transient toast message (feedback after every action). */
export function toast(message, isError = false) {
  const existing = document.querySelector(".toast");
  if (existing) existing.remove();
  const element = document.createElement("div");
  element.className = isError ? "toast toast-error" : "toast";
  element.setAttribute("role", isError ? "alert" : "status");
  element.append(isError ? warningIcon(18) : checkIcon(18), document.createTextNode(message));
  document.body.appendChild(element);
  setTimeout(() => element.remove(), 3000);
}

let lastRoute = null;

/** Renders the current route (if any) into #app. */
function renderCurrentRoute() {
  if (!lastRoute) return;
  const app = document.getElementById("app");
  app.textContent = "";
  lastRoute
    .load()
    .then((module) => module.render(app, lastRoute.params))
    .catch((error) => {
      console.error(error);
      toast("Failed to load page.", true);
    });
}

/** Re-renders the current page after a session change (sign out, login). */
function refreshCurrentRoute() {
  renderNavbar();
  renderCurrentRoute();
}

function onRouteChange(route) {
  // Guard private routes: anonymous users are redirected to sign in.
  if (route.name === "settings" || route.name === "new-article" || route.name === "edit-article") {
    if (!Session.current()) {
      location.hash = "#/login";
      return;
    }
  }
  lastRoute = route;
  renderNavbar();
  const app = document.getElementById("app");
  app.textContent = "";
  document.title = TITLES[route.name] || "Conduit";
  window.scrollTo({ top: 0 });
  route
    .load()
    .then((module) => module.render(app, route.params))
    .catch((error) => {
      console.error(error);
      toast("Failed to load page.", true);
    });
}

window.addEventListener("DOMContentLoaded", () => {
  Session.restore();
  setupMobileNav();
  startRouter(onRouteChange);
  renderNavbar();
  // Login/register/sign-out change the session without necessarily firing a
  // hashchange (e.g. already on "#/"): keep the navbar and page in sync.
  window.addEventListener("conduit:session-changed", () => {
    renderNavbar();
    // Anonymous users must not stay on a private page.
    if (lastRoute && ["settings", "new-article", "edit-article"].includes(lastRoute.name) && !Session.current()) {
      location.hash = "#/login";
      return;
    }
    renderCurrentRoute();
  });
});