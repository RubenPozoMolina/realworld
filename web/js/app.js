/**
 * app.js — entry point: session restore, router bootstrap, navbar state,
 * global toast feedback. Loads route modules lazily via dynamic import().
 */
import { startRouter } from "./router.js";
import { Session } from "./session.js";

const AUTH_ROUTES = new Set(["settings", "editor", "new-article"]);

function renderNavbar() {
  const target = document.getElementById("navbar-auth");
  target.textContent = "";
  const session = Session.current();

  if (session) {
    const profileLink = document.createElement("a");
    profileLink.className = "nav-link";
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
    name.textContent = session.username;
    profileLink.appendChild(name);
    target.appendChild(profileLink);

    const newArticle = document.createElement("a");
    newArticle.className = "btn btn-sm btn-outline-secondary";
    newArticle.href = "#/editor";
    newArticle.textContent = "New Article";
    target.appendChild(newArticle);

    const settings = document.createElement("a");
    settings.className = "btn btn-sm btn-outline-secondary";
    settings.href = "#/settings";
    settings.textContent = "Settings";
    target.appendChild(settings);

    const signOut = document.createElement("button");
    signOut.type = "button";
    signOut.className = "btn btn-sm btn-outline-danger";
    signOut.textContent = "Sign out";
    signOut.addEventListener("click", () => {
      Session.clear();
      toast("Signed out.");
      location.hash = "#/";
    });
    target.appendChild(signOut);
  } else {
    const signIn = document.createElement("a");
    signIn.className = "btn btn-sm btn-outline-secondary";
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

/** Shows a transient toast message (feedback after every action). */
export function toast(message, isError = false) {
  const existing = document.querySelector(".toast");
  if (existing) existing.remove();
  const element = document.createElement("div");
  element.className = isError ? "toast toast-error" : "toast";
  element.setAttribute("role", "status");
  element.textContent = message;
  document.body.appendChild(element);
  setTimeout(() => element.remove(), 3000);
}

function onRouteChange(route) {
  // Guard private routes: anonymous users are redirected to sign in.
  if (route.name === "settings" || route.name === "editor" || route.name === "edit-article") {
    if (!Session.current()) {
      location.hash = "#/login";
      return;
    }
  }
  renderNavbar();
  document.getElementById("app").textContent = "";
  document.title = "Conduit";
  route.load().catch((error) => {
    console.error(error);
    toast("Failed to load page.", true);
  });
}

window.addEventListener("DOMContentLoaded", () => {
  Session.restore();
  startRouter(onRouteChange);
  renderNavbar();
});