/**
 * shared.js — components shared by pages: article preview card, follow
 * button, favorite button, login prompt.
 */
import { h, avatar, authorInfo, formatDate, isSafeImage } from "../dom.js";
import { Session } from "../session.js";

/** Builds one .article-preview card. */
export function articlePreview(article, signedIn) {
  const meta = h("div", { class: "article-meta" }, [
    authorInfo(article.author, formatDate(article.createdAt)),
    favoriteButton(article, signedIn),
  ]);

  const title = h("a", { class: "preview-link", href: `#/article/${encodeURIComponent(article.slug)}` }, [
    h("h1", { text: article.title }),
  ]);
  const description = h("p", { text: article.description });
  const tagList = h("div", { class: "tag-list" }, (article.tagList || []).map((tag) =>
    h("a", { class: "tag-pill tag-default", href: `#/?tag=${encodeURIComponent(tag)}`, text: tag })
  ));

  const preview = h("div", { class: "preview-link" }, [
    h("div", {}, [title, description, tagList]),
    avatarPreview(article.author),
  ]);

  return h("article", { class: "article-preview" }, [meta, preview]);
}

function avatarPreview(author) {
  if (author && author.image && isSafeImage(author.image)) {
    return h("img", { class: "user-avatar fallback-image", src: author.image, alt: "", loading: "lazy" });
  }
  return h("div", { class: "user-avatar fallback-image", "aria-hidden": "true" });
}

/** Favorite button with optimistic-free state handling. */
export function favoriteButton(article, signedIn) {
  if (!signedIn) {
    return h("div", { class: "article-options" }, [
      h("span", { class: "counter", text: `${article.favoritesCount || 0}` }),
    ]);
  }
  const button = h("button", {
    type: "button",
    class: `btn btn-sm ${article.favorited ? "btn-primary" : "btn-outline-secondary"} pull-xs-right`,
    "aria-pressed": article.favorited ? "true" : "false",
    "aria-label": article.favorited ? "Unfavorite article" : "Favorite article",
  }, [article.favorited ? "Unfavorite" : "Favorite", h("span", { class: "counter", text: ` ${article.favoritesCount || 0}` })]);
  return h("div", { class: "article-options" }, [button]);
}

/** Follow button for profile pages. */
export function followButton(profile, onChange) {
  if (!Session.current()) return h("span");
  if (Session.current().username === profile.username) return h("span");
  const button = h("button", {
    type: "button",
    class: `btn btn-sm ${profile.following ? "btn-outline-danger" : "btn-outline-secondary"}`,
  }, [profile.following ? "Unfollow" : "Follow", h("span", { class: "sr-only", text: ` ${profile.username}` })]);
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const { api } = await import("../api.js");
      const data = profile.following ? await api.unfollow(profile.username) : await api.follow(profile.username);
      profile.following = data.profile.following;
      button.textContent = profile.following ? "Unfollow" : "Follow";
      button.className = `btn btn-sm ${profile.following ? "btn-outline-danger" : "btn-outline-secondary"}`;
      if (onChange) onChange(profile);
    } catch {
      button.textContent = profile.following ? "Unfollow" : "Follow";
    }
    button.disabled = false;
  });
  return button;
}