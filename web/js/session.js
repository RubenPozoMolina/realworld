/**
 * session.js — token persistence and the signed-in user state.
 * The token is kept in localStorage per the official frontend spec.
 */
const STORAGE_KEY = "conduit-token";
const USER_KEY = "conduit-user";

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
  },

  clear() {
    try {
      localStorage.removeItem(STORAGE_KEY);
      localStorage.removeItem(USER_KEY);
    } catch {
      /* ignore */
    }
  },

  restore() {
    // Nothing to restore beyond localStorage reads; kept for symmetry.
    return Session.current();
  },
};