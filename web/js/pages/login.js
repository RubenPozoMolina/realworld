/**
 * login.js — sign in page with client-side validation and server error list.
 */
import { api, errorList } from "../api.js";
import { Session } from "../session.js";
import { h, mount, errorMessages } from "../dom.js";
import { validateEmail, validatePassword } from "../validation.js";
import { toast } from "../app.js";

export async function render(container) {
  const emailInput = inputField("email", "Email", "text", "you@example.com");
  const passwordInput = inputField("password", "Password", "password", "");
  const errorContainer = h("div", { id: "auth-errors" });
  const submit = h("button", { type: "submit", class: "btn btn-lg btn-primary btn-block", disabled: true }, ["Sign in"]);

  const form = h("form", { novalidate: true }, [
    errorContainer,
    h("fieldset", {}, [
      h("legend", {}, ["Sign in"]),
      emailInput.group,
      passwordInput.group,
      submit,
    ]),
    h("p", { class: "help-text" }, [
      "Need an account? ",
      h("a", { href: "#/register", text: "Sign up" }),
    ]),
  ]);

  function validateForm() {
    const emailError = validateEmail(emailInput.input.value);
    const passwordError = emailInput.input.value.trim() ? null : "email can't be blank";
    submit.disabled = !!(emailError || !emailInput.input.value.trim() || !passwordInput.input.value.trim());
    return { emailError, passwordError };
  }

  for (const field of [emailInput.input, passwordInput.input]) {
    field.addEventListener("input", validateForm);
  }

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    errorContainer.textContent = "";
    submit.disabled = true;
    try {
      const data = await api.login(emailInput.input.value.trim(), passwordInput.input.value);
      Session.save(data.user.token, { username: data.user.username, image: data.user.image, email: data.user.email, bio: data.user.bio });
      toast(`Welcome back, ${data.user.username}!`);
      location.hash = "#/";
    } catch (error) {
      mount(errorContainer, [errorMessages(errorList(error))]);
      submit.disabled = false;
    }
  });

  mount(container, [
    h("div", { class: "page auth-page" }, [
      h("div", { class: "row" }, [
        h("div", { class: "col-md-9 auth-column" }, [form]),
      ]),
    ]),
  ]);
  emailInput.input.focus();
}

function inputField(name, label, type, placeholder) {
  const input = h("input", {
    class: "form-control",
    type,
    name,
    id: `field-${name}`,
    placeholder,
    required: true,
    autocomplete: type === "password" ? "current-password" : "email",
  });
  const group = h("div", { class: "form-group" }, [
    h("label", { for: `field-${name}`, text: label }),
    input,
  ]);
  return { input, group };
}