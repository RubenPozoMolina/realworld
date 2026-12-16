/**
 * register.js — sign up page.
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages } from "../dom.js";
import { validateUsername, validateEmail, validatePassword } from "../validation.js";
import { toast } from "../app.js";

export async function render(container) {
  const username = field("username", "Username", "text", "yourname");
  const email = field("email", "Email", "email", "you@example.com");
  const password = field("password", "Password", "password", "");
  const errorContainer = h("div", { id: "auth-errors" });
  const submit = h("button", { type: "submit", class: "btn btn-lg btn-primary btn-block", disabled: true }, ["Sign up"]);

  function refresh() {
    const filled =
      username.input.value.trim() && email.input.value.trim() && password.input.value.trim();
    submit.disabled = !filled;
  }
  for (const item of [username, email, password]) item.input.addEventListener("input", refresh);

  const form = h("form", { novalidate: true }, [
    errorContainer,
    h("fieldset", {}, [
      h("legend", {}, ["Sign up"]),
      username.group,
      email.group,
      password.group,
      submit,
    ]),
    h("p", { class: "help-text" }, [
      "Have an account? ",
      h("a", { href: "#/login", text: "Sign in" }),
    ]),
  ]);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    errorContainer.textContent = "";

    // Client-side mirror of the server rules; the server remains authoritative.
    const problems = [
      validateUsername(username.input.value),
      validateEmail(email.input.value),
      validatePassword(password.input.value),
    ].filter(Boolean);
    if (problems.length) {
      mount(errorContainer, [errorMessages(problems)]);
      return;
    }

    submit.disabled = true;
    try {
      const data = await api.register(username.input.value.trim(), email.input.value.trim(), password.input.value);
      Session.save(data.user.token, { username: data.user.username, image: data.user.image, email: data.user.email, bio: data.user.bio });
      toast(`Welcome, ${data.user.username}!`);
      location.hash = "#/";
    } catch (error) {
      mount(errorContainer, [errorMessages(errorList(error))]);
      submit.disabled = false;
    }
  });

  mount(container, [
    h("div", { class: "page auth-page" }, [
      h("div", { class: "row" }, [h("div", { class: "col-md-9 auth-column" }, [form])]),
    ]),
  ]);
  username.input.focus();
}

function field(name, label, type, placeholder) {
  const input = h("input", {
    class: "form-control",
    type,
    name,
    id: `field-${name}`,
    placeholder,
    required: true,
    autocomplete: type === "password" ? "new-password" : type === "email" ? "email" : "username",
  });
  const group = h("div", { class: "form-group" }, [
    h("label", { for: `field-${name}`, text: label }),
    input,
  ]);
  return { input, group };
}