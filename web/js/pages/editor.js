/**
 * editor.js — create or edit an article. Route: #/editor (new) and
 * #/editor/:slug (edit). Guarded by app.js (signed-in users only).
 */
import { api, errorList } from "../api.js";
import { h, mount, errorMessages } from "../dom.js";
import { validateTitle, validateDescription, validateBody, validateTags } from "../validation.js";
import { toast } from "../app.js";

export async function render(container, params) {
  const slug = params && params.slug;
  let initial = { title: "", description: "", body: "", tagList: "" };
  let heading = "Create New Article";

  if (slug) {
    heading = "Edit Article";
    try {
      const data = await api.article(slug);
      initial = {
        title: data.article.title,
        description: data.article.description,
        body: data.article.body,
        tagList: (data.article.tagList || []).join(", "),
      };
    } catch (error) {
      mount(container, [h("div", { class: "page" }, [errorMessages(errorList(error))])]);
      return;
    }
  }

  const title = textInput("title", "Title", initial.title);
  const description = textInput("description", "Description", initial.description);
  const body = textareaInput("body", "Body", initial.body);
  const tags = textInput("tags", "Tags (comma separated)", initial.tagList);
  const errorContainer = h("div", { id: "editor-errors" });
  const submit = h("button", { type: "submit", class: "btn btn-lg btn-primary btn-block" }, [heading === "Edit Article" ? "Update Article" : "Publish Article"]);

  const form = h("form", { novalidate: true }, [
    errorContainer,
    h("fieldset", {}, [
      h("legend", {}, [heading]),
      title.group,
      description.group,
      body.group,
      tags.group,
      h("p", { class: "help-text", text: "Tags are separated by commas; the slug is generated from the title." }),
      submit,
    ]),
  ]);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    errorContainer.textContent = "";

    const tagValues = tags.input.value.split(",").map((value) => value.trim()).filter(Boolean);
    const problems = [
      validateTitle(title.input.value),
      validateDescription(description.input.value),
      validateBody(body.input.value),
      validateTags(tagValues),
    ].filter(Boolean);
    if (problems.length) {
      mount(errorContainer, [errorMessages(problems)]);
      return;
    }

    submit.disabled = true;
    const article = {
      title: title.input.value.trim(),
      description: description.input.value.trim(),
      body: body.input.value,
      tagList: tagValues,
    };
    try {
      const data = slug ? await api.updateArticle(slug, article) : await api.createArticle(article);
      toast(slug ? "Article updated." : "Article published.");
      location.hash = `#/article/${encodeURIComponent(data.article.slug)}`;
    } catch (error) {
      mount(errorContainer, [errorMessages(errorList(error))]);
      submit.disabled = false;
    }
  });

  mount(container, [
    h("div", { class: "page editor-page" }, [
      h("div", { class: "row" }, [h("div", { class: "col-md-9 editor-column" }, [form])]),
    ]),
  ]);
  title.input.focus();
}

function textInput(name, label, value) {
  const input = h("input", { class: "form-control", type: "text", name, id: `field-${name}`, value });
  return { input, group: h("div", { class: "form-group" }, [h("label", { for: `field-${name}`, text: label }), input]) };
}

function textareaInput(name, label, value) {
  const input = h("textarea", { class: "form-control", name, id: `field-${name}`, rows: "10" });
  input.value = value || "";
  return { input, group: h("div", { class: "form-group" }, [h("label", { for: `field-${name}`, text: label }), input]) };
}