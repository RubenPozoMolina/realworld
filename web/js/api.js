/**
 * api.js — fetch wrapper for the RealWorld API. Injects the Authorization
 * header, normalizes errors (422 field errors, 401, 403, 404) and never uses
 * innerHTML anywhere in the frontend.
 */
import { Session } from "./session.js";

export class ApiError extends Error {
  constructor(status, fields, message) {
    super(message);
    this.status = status;
    this.fields = fields || {};
  }
}

function headers(withAuth) {
  const result = { "Content-Type": "application/json" };
  if (withAuth) {
    const token = Session.token();
    if (token) result.Authorization = `Token ${token}`;
  }
  return result;
}

async function request(method, path, body, withAuth = true) {
  const response = await fetch(path, {
    method,
    headers: headers(withAuth && !!Session.token()),
    body: body === undefined ? undefined : JSON.stringify(body),
  });

  if (response.status === 401 && withAuth) {
    Session.clear();
  }

  if (response.ok) {
    if (response.status === 204) return null;
    return response.json();
  }

  let fields = {};
  let message = `Request failed with status ${response.status}`;
  try {
    const data = await response.json();
    if (data && data.errors) fields = data.errors;
  } catch {
    /* non-JSON error body */
  }
  throw new ApiError(response.status, fields, message);
}

export const api = {
  // Users
  login: (email, password) =>
    request("POST", "/api/users/login", { user: { email, password } }, false),
  register: (username, email, password) =>
    request("POST", "/api/users", { user: { username, email, password } }, false),
  current: () => request("GET", "/api/user"),
  update: (updates) => request("PUT", "/api/user", { user: updates }),

  // Profiles
  profile: (username) => request("GET", `/api/profiles/${encodeURIComponent(username)}`),
  follow: (username) => request("POST", `/api/profiles/${encodeURIComponent(username)}/follow`),
  unfollow: (username) => request("DELETE", `/api/profiles/${encodeURIComponent(username)}/follow`),

  // Articles
  listArticles: (filters = {}) => {
    const query = new URLSearchParams();
    for (const [key, value] of Object.entries(filters)) {
      if (value !== undefined && value !== null && value !== "") query.set(key, value);
    }
    const suffix = query.toString() ? `?${query.toString()}` : "";
    return request("GET", `/api/articles${suffix}`, undefined, false);
  },
  article: (slug) => request("GET", `/api/articles/${encodeURIComponent(slug)}`, undefined, false),
  createArticle: (article) => request("POST", "/api/articles", { article }),
  updateArticle: (slug, article) => request("PUT", `/api/articles/${encodeURIComponent(slug)}`, { article }),
  deleteArticle: (slug) => request("DELETE", `/api/articles/${encodeURIComponent(slug)}`),

  // Favorites
  favorite: (slug) => request("POST", `/api/articles/${encodeURIComponent(slug)}/favorite`),
  unfavorite: (slug) => request("DELETE", `/api/articles/${encodeURIComponent(slug)}/favorite`),

  // Comments
  comments: (slug) => request("GET", `/api/articles/${encodeURIComponent(slug)}/comments`, undefined, false),
  addComment: (slug, body) => request("POST", `/api/articles/${encodeURIComponent(slug)}/comments`, { comment: { body } }),
  deleteComment: (slug, id) => request("DELETE", `/api/articles/${encodeURIComponent(slug)}/comments/${id}`),

  // Tags
  tags: () => request("GET", "/api/tags", undefined, false),
};

/** Flattens ApiError field errors into the Conduit error list format. */
export function errorList(error) {
  if (!error || !error.fields) return ["Something went wrong."];
  const lines = [];
  for (const [field, messages] of Object.entries(error.fields)) {
    for (const message of Array.isArray(messages) ? messages : [messages]) {
      lines.push(`${field} ${message}`);
    }
  }
  return lines.length ? lines : ["Something went wrong."];
}