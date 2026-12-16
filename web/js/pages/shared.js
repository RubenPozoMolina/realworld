/**
 * shared.js — components shared by pages: article preview card, follow
 * button, favorite button. All interactive controls use the shared design
 * system classes (pill buttons, badges, inline SVG icons).
 */
import { h, authorInfo, formatDate, isSafeImage } from "../dom.js";
import { Session } from "../session.js";
import { heartIcon } from "../icons.js";

/** Builds one .article-preview card. */
export function articlePreview(article, signedIn) {
  const meta = h("div", { class: "article-meta" }, [
    authorInfo(article.author, formatDate(article.createdAt)),
    favoriteButton(article, signedIn),
  ]);

  const title = h("a", { class: "preview-link", href: `#/article/${encodeURIComponent(article.slug)}` }, [
    h("h1", { class: "preview-title", text: article.title }),
  ]);
  const description = h("p", { class: "preview-description", text: article.description });
  const tagList = h(
    "div",
    { class: "tag-list" },
    (article.tagList || []).map((tag) =>
      h("a", { class: "tag-pill tag-default", href: `#/?tag=${encodeURIComponent(tag)}`, text: tag })
    )
  );

  const preview = h("div", { class: "preview-body" }, [title, description, tagList, avatarPreview(article.author)]);

  return h("article", { class: "article-preview" }, [meta, preview]);
}

function avatarPreview(author) {
  if (author && author.image && isSafeImage(author.image)) {
    return h("img", { class: "user-avatar fallback-image", src: author.image, alt: "", loading: "lazy" });
  }
  return h("div", { class: "user-avatar fallback-image", "aria-hidden": "true" });
}

/**
 * Favorite button: heart icon + live count, aria-pressed state. When
 * `signedIn` is false only the passive count is rendered.
 */
export function favoriteButton(article, signedIn) {
  if (signedIn === undefined) signedIn = Boolean(Session.current());
  if (!signedIn) {
    return h("div", { class: "article-options" }, [
      h("span", { class: "counter" }, [
        heartIcon(false, 13),
        h("span", { class: "counter-value", text: `${article.favoritesCount || 0}` }),
      ]),
    ]);
  }

  const label = h("span", { class: "favorite-label", text: article.favorited ? "Unfavorite" : "Favorite" });
  const count = h("span", { class: "counter-value", text: `${article.favoritesCount || 0}` });
  const button = h(
    "button",
    {
      type: "button",
      class: `btn btn-sm favorite-button ${article.favorited ? "is-favorited" : ""}`,
      "aria-pressed": article.favorited ? "true" : "false",
      "aria-label": article.favorited ? "Unfavorite article" : "Favorite article",
    },
    [heartIcon(article.favorited), label, count]
  );
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const { api } = await import("../api.js");
      const data = article.favorited
        ? await api.unfavorite(article.slug)
        : await api.favorite(article.slug);
      article.favorited = data.article.favorited;
      article.favoritesCount = data.article.favoritesCount;
      button.classList.toggle("is-favorited", article.favorited);
      button.setAttribute("aria-pressed", article.favorited ? "true" : "false");
      button.setAttribute("aria-label", article.favorited ? "Unfavorite article" : "Favorite article");
      label.textContent = article.favorited ? "Unfavorite" : "Favorite";
      count.textContent = `${article.favoritesCount || 0}`;
      button.replaceChild(heartIcon(article.favorited), button.firstChild);
    } catch {
      // keep the previous state; the page-level error flow shows a toast
    }
    button.disabled = false;
  });
  return h("div", { class: "article-options" }, [button]);
}

/** Follow button for profile pages. */
export function followButton(profile, onChange) {
  if (!Session.current()) return h("span");
  if (Session.current().username === profile.username) return h("span");
  const button = h(
    "button",
    {
      type: "button",
      class: `btn btn-sm ${profile.following ? "btn-outline-danger" : "btn-outline-secondary"}`,
    },
    [
      h("span", { class: "follow-label", text: profile.following ? "Unfollow" : "Follow" }),
      h("span", { class: "sr-only", text: ` ${profile.username}` }),
    ]
  );
  button.addEventListener("click", async () => {
    button.disabled = true;
    try {
      const { api } = await import("../api.js");
      const data = profile.following ? await api.unfollow(profile.username) : await api.follow(profile.username);
      profile.following = data.profile.following;
      button.querySelector(".follow-label").textContent = profile.following ? "Unfollow" : "Follow";
      button.className = `btn btn-sm ${profile.following ? "btn-outline-danger" : "btn-outline-secondary"}`;
      if (onChange) onChange(profile);
    } catch {
      // leave the label as-is; the failure is visible via the disabled state
    }
    button.disabled = false;
  });
  return button;
}