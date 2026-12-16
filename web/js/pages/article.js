/**
 * article.js — single article page: markdown body rendered safely, comments,
 * follow and favorite buttons, edit/delete for the author only.
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages, avatar, formatDate } from "../dom.js";
import { renderMarkdown } from "../markdown.js";
import { followButton } from "./shared.js";
import { toast } from "../app.js";

export async function render(container, params) {
  const slug = params.slug;
  mount(container, [h("div", { class: "loading-state", text: "Loading article…" })]);

  let article;
  try {
    const data = await api.article(slug);
    article = data.article;
  } catch (error) {
    mount(container, [h("div", { class: "page" }, [errorMessages(errorList(error))])]);
    return;
  }

  const session = Session.current();
  const isAuthor = session && session.username === article.author.username;

  // Favorite button (authenticated users only).
  const favoriteBtn = h("button", {
    type: "button",
    class: `btn btn-sm ${article.favorited ? "btn-primary" : "btn-outline-secondary"}`,
    disabled: !session,
  }, [article.favorited ? "Unfavorite" : "Favorite Article", h("span", { class: "counter", text: ` ${article.favoritesCount}` })]);
  favoriteBtn.addEventListener("click", async () => {
    favoriteBtn.disabled = true;
    try {
      const data = article.favorited ? await api.unfavorite(article.slug) : await api.favorite(article.slug);
      article.favorited = data.article.favorited;
      article.favoritesCount = data.article.favoritesCount;
      favoriteBtn.textContent = "";
      favoriteBtn.appendChild(document.createTextNode(article.favorited ? "Unfavorite" : "Favorite Article"));
      favoriteBtn.appendChild(h("span", { class: "counter", text: ` ${article.favoritesCount}` }));
      favoriteBtn.className = `btn btn-sm ${article.favorited ? "btn-primary" : "btn-outline-secondary"}`;
    } catch (error) {
      toast("Could not update favorite.", true);
    }
    favoriteBtn.disabled = !session;
  });

  const authorActions = h("div", { class: "article-options" });
  if (isAuthor) {
    const edit = h("a", { class: "btn btn-sm btn-outline-secondary", href: `#/editor/${encodeURIComponent(article.slug)}`, text: "Edit Article" });
    const remove = h("button", { type: "button", class: "btn btn-sm btn-outline-danger", text: "Delete Article" });
    remove.addEventListener("click", async () => {
      if (!confirm("Delete this article? This cannot be undone.")) return;
      try {
        await api.deleteArticle(article.slug);
        toast("Article deleted.");
        location.hash = "#/";
      } catch (error) {
        toast("Could not delete the article.", true);
      }
    });
    authorActions.append(edit, remove);
  }

  const meta = h("div", { class: "article-meta" }, [
    h("div", { class: "info" }, [
      avatar(article.author, "user-avatar"),
      h("a", { class: "author-link", href: `#/profile/${encodeURIComponent(article.author.username)}`, text: article.author.username }),
      h("span", { class: "date", text: formatDate(article.createdAt) }),
    ]),
    h("div", { class: "pull-xs-right" }, [favoriteBtn]),
  ]);

  const tagList = h("div", { class: "tag-list" }, (article.tagList || []).map((tag) =>
    h("a", { class: "tag-pill tag-default", href: `#/?tag=${encodeURIComponent(tag)}`, text: tag })
  ));

  // Markdown body: rendered into DOM nodes, never innerHTML.
  const content = h("div", { class: "article-content" });
  content.appendChild(renderMarkdown(article.body, document));

  const commentsSection = h("section", { class: "comments-section", "aria-label": "Comments" }, [
    h("h2", { text: "Comments" }),
    h("div", { id: "comments-list" }, [h("div", { class: "loading-state", text: "Loading comments…" })]),
    session
      ? commentForm(article.slug)
      : h("p", { class: "help-text" }, [h("a", { href: "#/login", text: "Sign in" }), " to comment."]),
  ]);

  mount(container, [
    h("div", { class: "banner banner-article" }),
    h("div", { class: "page article-page" }, [
      h("div", { class: "row" }, [
        h("div", { class: "col-md-9" }, [
          h("div", { class: "article-post" }, [
            h("h1", { text: article.title }),
            meta,
            tagList,
            h("hr"),
            content,
            authorActions,
          ]),
          commentsSection,
        ]),
        h("div", { class: "col-md-3" }, [
          h("div", { class: "sidebar" }, [
            h("p", { text: `${article.author.username}` }),
            followButton(article.author),
          ]),
        ]),
      ]),
    ]),
  ]);

  loadComments(article.slug);
}

function commentForm(slug) {
  const input = h("textarea", { class: "form-control", rows: "3", placeholder: "Write a comment…", "aria-label": "Comment body" });
  const submit = h("button", { type: "submit", class: "btn btn-sm btn-primary", text: "Post Comment" });
  const form = h("form", { class: "comment-form", novalidate: true }, [input, submit]);
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const body = input.value.trim();
    if (!body) return;
    submit.disabled = true;
    try {
      await api.addComment(slug, body);
      input.value = "";
      toast("Comment posted.");
      loadComments(slug);
    } catch (error) {
      toast("Could not post the comment.", true);
    }
    submit.disabled = false;
  });
  return form;
}

async function loadComments(slug) {
  const target = document.getElementById("comments-list");
  if (!target) return;
  try {
    const data = await api.comments(slug);
    const comments = data.comments || [];
    if (comments.length === 0) {
      mount(target, [h("p", { class: "empty-state", text: "No comments yet." })]);
      return;
    }
    const session = Session.current();
    mount(
      target,
      comments.map((comment) => {
        const isAuthor = session && session.username === comment.author.username;
        const deleteBtn = isAuthor
          ? h("button", {
              type: "button",
              class: "btn btn-sm btn-outline-danger comment-delete",
              text: "Delete",
              onclick: async () => {
                try {
                  await api.deleteComment(slug, comment.id);
                  toast("Comment deleted.");
                  loadComments(slug);
                } catch {
                  toast("Could not delete the comment.", true);
                }
              },
            })
          : null;
        return h("div", { class: "card comment-card" }, [
          h("div", { class: "comment-author" }, [
            avatar(comment.author, "user-avatar-small"),
            h("a", { href: `#/profile/${encodeURIComponent(comment.author.username)}`, text: comment.author.username }),
            h("span", { class: "date", text: formatDate(comment.createdAt) }),
          ]),
          h("div", { class: "comment-body", text: comment.body }),
          deleteBtn ? h("div", {}, [deleteBtn]) : null,
        ]);
      })
    );
  } catch {
    mount(target, [h("p", { class: "empty-state", text: "Could not load comments." })]);
  }
}