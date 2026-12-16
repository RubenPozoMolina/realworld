/**
 * session.js — token persistence and the signed-in user state.
 * The token is kept in localStorage per the official frontend spec.
 */
const STORAGE_KEY = "conduit-token";
const USER_KEY = "conduit-user";

/** Announces session changes so the navbar (and current page) can react,
 *  even when no hashchange event fires (e.g. already on "#/"). */
function announceChange() {
  if (typeof window === "undefined" || typeof window.dispatchEvent !== "function") return;
  window.dispatchEvent(new CustomEvent("conduit:session-changed"));
}

export const Session = {
  current() {
    try {
      const raw = localStorage.getItem(USER_KEY);
      return raw ? JSON.parse(raw) : null;
    } catch {
      return null;
    }
  },

  token() {
    try {
      return localStorage.getItem(STORAGE_KEY);
    } catch {
      return null;
    }
  },

  save(token, user) {
    try {
      localStorage.setItem(STORAGE_KEY, token);
      localStorage.setItem(USER_KEY, JSON.stringify(user));
    } catch {
      /* storage unavailable: session lives only in memory for this page */
    }
    announceChange();
  },

  clear() {
    try {
      localStorage.removeItem(STORAGE_KEY);
      localStorage.removeItem(USER_KEY);
    } catch {
      /* ignore */
    }
    announceChange();
  },

  restore() {
    // Nothing to restore beyond localStorage reads; kept for symmetry.
    return Session.current();
  },
};