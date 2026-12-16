/**
 * validation.js — client-side mirror of the server validation rules.
 * Pure module: no DOM, testable under `node --test`.
 */

export const LIMITS = {
  usernameMin: 1,
  usernameMax: 40,
  passwordMin: 8,
  passwordMax: 128,
  titleMax: 200,
  descriptionMax: 500,
  bodyMax: 100000,
  tagsMax: 20,
  tagMax: 40,
  commentMax: 5000,
  bioMax: 1000,
  imageMax: 2048,
};

const USERNAME_RE = /^[A-Za-z0-9_-]+$/;
const EMAIL_RE = /^[^\s@]+@[^\s@.]+(\.[^\s@.]+)+$/;

export function validateUsername(value) {
  const trimmed = (value || "").trim();
  if (trimmed.length < LIMITS.usernameMin || trimmed.length > LIMITS.usernameMax) {
    return `username must be 1-${LIMITS.usernameMax} characters`;
  }
  if (!USERNAME_RE.test(trimmed)) {
    return "username can contain only letters, digits, _ or -";
  }
  return null;
}

export function validateEmail(value) {
  const trimmed = (value || "").trim();
  if (!trimmed || trimmed.length > 254 || !EMAIL_RE.test(trimmed)) {
    return "email is not valid";
  }
  return null;
}

export function validatePassword(value) {
  const trimmed = (value || "").trim();
  if (trimmed.length < LIMITS.passwordMin || trimmed.length > LIMITS.passwordMax) {
    return `password must be ${LIMITS.passwordMin}-${LIMITS.passwordMax} characters`;
  }
  return null;
}

export function validateTitle(value) {
  const trimmed = (value || "").trim();
  if (!trimmed || trimmed.length > LIMITS.titleMax) return "title can't be blank";
  return null;
}

export function validateDescription(value) {
  const trimmed = (value || "").trim();
  if (!trimmed || trimmed.length > LIMITS.descriptionMax) return "description can't be blank";
  return null;
}

export function validateBody(value) {
  const trimmed = (value || "").trim();
  if (!trimmed || trimmed.length > LIMITS.bodyMax) return "body can't be blank";
  return null;
}

export function validateComment(value) {
  const trimmed = (value || "").trim();
  if (!trimmed || trimmed.length > LIMITS.commentMax) return "comment can't be blank";
  return null;
}

export function validateTags(values) {
  if (!Array.isArray(values)) return "tags must be a list";
  if (values.length > LIMITS.tagsMax) return `at most ${LIMITS.tagsMax} tags`;
  for (const tag of values) {
    const trimmed = (tag || "").trim();
    if (!trimmed || trimmed.length > LIMITS.tagMax) return "each tag must be 1-40 characters";
  }
  return null;
}

export function validateBio(value) {
  if (!value) return null;
  if (value.length > LIMITS.bioMax) return `bio must be at most ${LIMITS.bioMax} characters`;
  return null;
}

export function validateImageUrl(value) {
  if (!value) return null;
  if (value.length > LIMITS.imageMax) return `image must be at most ${LIMITS.imageMax} characters`;
  const lowered = value.trim().toLowerCase();
  if (!lowered.startsWith("http://") && !lowered.startsWith("https://")) {
    return "image must be an http or https URL";
  }
  return null;
}