/**
 * profile.js — user profile: author info, follow button, tabs for the
 * user's articles and (for your own profile or via route) favorited articles.
 * Routes: #/profile/:username and #/profile/:username/favorites
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages, avatar, formatDate } from "../dom.js";
import { followButton } from "./shared.js";
import { toast } from "../app.js";

const PAGE_SIZE = 10;

export async function render(container, params) {
  const username = params.username;
  // The router passes name "profile-favorites" for the favorites tab; the
  // params object itself has no `favorites` key, so detect via the hash.
  const showFavorites = location.hash.includes("/favorites");
  mount(container, [h("div", { class: "loading-state", text: "Loading profile…" })]);

  let profile;
  try {
    const data = await api.profile(username);
    profile = data.profile;
  } catch (error) {
    mount(container, [h("div", { class: "page" }, [errorMessages(errorList(error))])]);
    return;
  }

  const isSelf = Session.current() && Session.current().username === profile.username;

  const header = h("div", { class: "profile-page" }, [
    h("div", { class: "user-info" }, [
      avatar(profile, "user-avatar"),
      h("h2", { text: profile.username }),
      h("p", { text: profile.bio || "" }),
      h("div", {}, [followButton(profile)]),
    ]),
  ]);

  const tabs = h("div", { class: "feed-toggle" }, [
    h("div", { class: "nav-links", role: "tablist" }, [
      tabLink("My Articles", `#/profile/${encodeURIComponent(profile.username)}`, !showFavorites),
      tabLink("Favorited Articles", `#/profile/${encodeURIComponent(profile.username)}/favorites`, showFavorites),
    ]),
  ]);

  const listContainer = h("div", { id: "profile-articles" }, [
    h("div", { class: "loading-state", text: "Loading articles…" }),
  ]);
  const pagination = h("div", { class: "pagination", id: "profile-pagination" });

  mount(container, [
    h("div", { class: "page" }, [header, tabs, listContainer, pagination]),
  ]);

  loadArticles(profile.username, showFavorites, listContainer, pagination);
}

function tabLink(label, href, active) {
  return h("a", { class: active ? "active" : "", href, text: label, "aria-current": active ? "page" : null });
}

async function loadArticles(username, favorites, listContainer, pagination) {
  const filters = favorites
    ? { favorited: username, limit: PAGE_SIZE, offset: 0 }
    : { author: username, limit: PAGE_SIZE, offset: 0 };

  try {
    const data = await api.listArticles(filters);
    const articles = data.articles || [];
    if (articles.length === 0) {
      mount(listContainer, [h("div", { class: "empty-state", text: favorites ? "No favorited articles." : "No articles yet." })]);
      mount(pagination, []);
      return;
    }
    const session = Session.current();
    mount(
      listContainer,
      articles.map((article) => previewCard(article, session))
    );
    const pages = Math.ceil((data.articlesCount || 0) / PAGE_SIZE);
    const links = [];
    for (let page = 1; page <= pages; page += 1) {
      links.push(
        h("button", {
          type: "button",
          class: `page-link${page === 1 ? " active" : ""}`,
          onclick: async () => {
            filters.offset = (page - 1) * PAGE_SIZE;
            try {
              const next = await api.listArticles(filters);
              mount(listContainer, next.articles.map((article) => previewCard(article, session)));
              links.forEach((link, index) => {
                link.className = `page-link${index === page - 1 ? " active" : ""}`;
              });
            } catch {
              toast("Could not load more articles.", true);
            }
          },
        }, [String(page)])
      );
    }
    mount(pagination, links);
  } catch (error) {
    mount(listContainer, [errorMessages(errorList(error))]);
  }
}

function previewCard(article, session) {
  const meta = h("div", { class: "article-meta" }, [
    h("div", { class: "info" }, [
      avatar(article.author, "user-avatar"),
      h("a", { href: `#/profile/${encodeURIComponent(article.author.username)}`, text: article.author.username }),
      h("span", { class: "date", text: formatDate(article.createdAt) }),
    ]),
    h("div", { class: "article-options" }, [
      h("span", { class: "counter", text: `${article.favoritesCount} favorites` }),
    ]),
  ]);
  return h("article", { class: "article-preview" }, [
    meta,
    h("div", { class: "preview-link" }, [
      h("div", {}, [
        h("a", { class: "preview-title", href: `#/article/${encodeURIComponent(article.slug)}` }, [h("h1", { text: article.title })]),
        h("p", { text: article.description }),
        h("div", { class: "tag-list" }, (article.tagList || []).map((tag) =>
          h("a", { class: "tag-pill tag-default", href: `#/?tag=${encodeURIComponent(tag)}`, text: tag })
        )),
      ]),
      avatar(article.author, "user-avatar fallback-image"),
    ]),
  ]);
}