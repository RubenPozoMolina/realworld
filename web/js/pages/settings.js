/**
 * settings.js — user settings: username, email, password, avatar, bio.
 * Reachable from the navbar when signed in; guarded by app.js.
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages } from "../dom.js";
import { validateUsername, validateEmail, validatePassword, validateImageUrl, validateBio } from "../validation.js";
import { toast } from "../app.js";

export async function render(container) {
  const session = Session.current();
  if (!session) {
    location.hash = "#/login";
    return;
  }

  // Load the authoritative current profile from the server.
  let current = { username: session.username, email: session.email || "", image: session.image || "", bio: session.bio || "" };
  try {
    const data = await api.current();
    current = { username: data.user.username, email: data.user.email, image: data.user.image || "", bio: data.user.bio || "" };
  } catch {
    /* fall back to the cached session */
  }

  const username = textInput("username", "Username", current.username);
  const email = textInput("email", "Email", current.email, "email");
  const image = textInput("image", "Avatar image (URL)", current.image, "url");
  const bio = textareaInput("bio", "Bio", current.bio);
  const password = passwordInput("password", "New password (optional)", "");
  const errorContainer = h("div", { id: "settings-errors" });
  const submit = h("button", { type: "submit", class: "btn btn-lg btn-primary btn-block" }, ["Update Settings"]);

  const form = h("form", { novalidate: true }, [
    errorContainer,
    h("fieldset", {}, [
      h("legend", {}, ["Your Settings"]),
      username.group,
      email.group,
      image.group,
      bio.group,
      password.group,
      submit,
    ]),
  ]);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    errorContainer.textContent = "";

    const problems = [
      validateUsername(username.input.value),
      validateEmail(email.input.value),
      validateImageUrl(image.input.value.trim()),
      validateBio(bio.input.value),
    ].filter(Boolean);
    if (password.input.value.trim()) {
      const passwordError = validatePassword(password.input.value);
      if (passwordError) problems.push(passwordError);
    }
    if (problems.length) {
      mount(errorContainer, [errorMessages(problems)]);
      return;
    }

    submit.disabled = true;
    const updates = {
      username: username.input.value.trim(),
      email: email.input.value.trim(),
      image: image.input.value.trim() || null,
      bio: bio.input.value.trim() || null,
    };
    if (password.input.value.trim()) updates.password = password.input.value;

    try {
      const data = await api.update(updates);
      Session.save(data.user.token, { username: data.user.username, image: data.user.image, email: data.user.email, bio: data.user.bio });
      toast("Settings updated.");
      location.hash = `#/profile/${encodeURIComponent(data.user.username)}`;
    } catch (error) {
      mount(errorContainer, [errorMessages(errorList(error))]);
      submit.disabled = false;
    }
  });

  mount(container, [
    h("div", { class: "page settings-page" }, [
      h("div", { class: "row" }, [h("div", { class: "col-md-9 settings-column" }, [form])]),
    ]),
  ]);
}

function textInput(name, label, value, type = "text") {
  const input = h("input", { class: "form-control", type, name, id: `field-${name}`, value });
  return { input, group: h("div", { class: "form-group" }, [h("label", { for: `field-${name}`, text: label }), input]) };
}

function passwordInput(name, label, value) {
  const input = h("input", { class: "form-control", type: "password", name, id: `field-${name}`, value, autocomplete: "new-password" });
  return { input, group: h("div", { class: "form-group" }, [h("label", { for: `field-${name}`, text: label }), input]) };
}

function textareaInput(name, label, value) {
  const input = h("textarea", { class: "form-control", name, id: `field-${name}`, rows: "3" });
  input.value = value || "";
  return { input, group: h("div", { class: "form-group" }, [h("label", { for: `field-${name}`, text: label }), input]) };
}