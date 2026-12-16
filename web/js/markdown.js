/**
 * markdown.js — tiny hand-written markdown renderer that builds DOM nodes.
 * No innerHTML is ever used: every element is created with document APIs,
 * link targets are allow-listed to http/https/mailto with rel="noopener
 * noreferrer nofollow", and image src values are validated.
 *
 * Supported subset: headings (#..###), paragraphs, emphasis (*em*, **strong**),
 * inline code, fenced code blocks, unordered lists, ordered lists, links,
 * images and blockquotes.
 */

const SAFE_LINK_RE = /^(https?:|mailto:)/i;

/** Renders a markdown string into a DocumentFragment. */
export function renderMarkdown(source, document) {
  const fragment = document.createDocumentFragment();
  const lines = String(source || "").split("\n");
  let index = 0;
  while (index < lines.length) {
    const line = lines[index];
    if (line.trim() === "") {
      index += 1;
      continue;
    }
    // Fenced code block
    if (line.trim().startsWith("```")) {
      const buffer = [];
      index += 1;
      while (index < lines.length && !lines[index].trim().startsWith("```")) {
        buffer.push(lines[index]);
        index += 1;
      }
      index += 1; // closing fence
      const pre = document.createElement("pre");
      const code = document.createElement("code");
      code.textContent = buffer.join("\n");
      pre.appendChild(code);
      fragment.appendChild(pre);
      continue;
    }
    // Heading
    const heading = line.match(/^(#{1,3})\s+(.*)$/);
    if (heading) {
      const level = heading[1].length;
      const element = document.createElement(`h${level}`);
      appendInline(element, heading[2], document);
      fragment.appendChild(element);
      index += 1;
      continue;
    }
    // Blockquote
    if (line.trim().startsWith(">")) {
      const buffer = [];
      while (index < lines.length && lines[index].trim().startsWith(">")) {
        buffer.push(lines[index].trim().replace(/^>\s?/, ""));
        index += 1;
      }
      const blockquote = document.createElement("blockquote");
      appendInline(blockquote, buffer.join(" "), document);
      fragment.appendChild(blockquote);
      continue;
    }
    // Unordered list
    if (/^\s*[-*+]\s+/.test(line)) {
      const list = document.createElement("ul");
      while (index < lines.length && /^\s*[-*+]\s+/.test(lines[index])) {
        const item = document.createElement("li");
        appendInline(item, lines[index].replace(/^\s*[-*+]\s+/, ""), document);
        list.appendChild(item);
        index += 1;
      }
      fragment.appendChild(list);
      continue;
    }
    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const list = document.createElement("ol");
      while (index < lines.length && /^\s*\d+\.\s+/.test(lines[index])) {
        const item = document.createElement("li");
        appendInline(item, lines[index].replace(/^\s*\d+\.\s+/, ""), document);
        list.appendChild(item);
        index += 1;
      }
      fragment.appendChild(list);
      continue;
    }
    // Paragraph: consume until blank line
    const buffer = [line];
    index += 1;
    while (index < lines.length && lines[index].trim() !== "" && !isBlockStart(lines[index])) {
      buffer.push(lines[index]);
      index += 1;
    }
    const paragraph = document.createElement("p");
    appendInline(paragraph, buffer.join(" "), document);
    fragment.appendChild(paragraph);
  }
  return fragment;
}

function isBlockStart(line) {
  return (
    line.trim().startsWith("```") ||
    /^#{1,3}\s/.test(line) ||
    line.trim().startsWith(">") ||
    /^\s*[-*+]\s+/.test(line) ||
    /^\s*\d+\.\s+/.test(line)
  );
}

/**
 * Parses inline markdown (**em**, *em*, `code`, [text](url), ![alt](url))
 * and appends DOM nodes. All text goes through textContent; URLs are
 * allow-listed. Event-handler-looking URLs are never rendered as links.
 */
export function appendInline(element, text, document) {
  const source = String(text || "");
  let index = 0;
  let buffer = "";

  const flushText = () => {
    if (buffer) {
      element.appendChild(document.createTextNode(buffer));
      buffer = "";
    }
  };

  while (index < source.length) {
    // Inline code
    if (source[index] === "`") {
      const end = source.indexOf("`", index + 1);
      if (end !== -1) {
        flushText();
        const code = document.createElement("code");
        code.textContent = source.slice(index + 1, end);
        element.appendChild(code);
        index = end + 1;
        continue;
      }
    }
    // Bold
    if (source.startsWith("**", index)) {
      const end = source.indexOf("**", index + 2);
      if (end !== -1) {
        flushText();
        const strong = document.createElement("strong");
        appendInline(strong, source.slice(index + 2, end), document);
        element.appendChild(strong);
        index = end + 2;
        continue;
      }
    }
    // Emphasis
    if (source[index] === "*" || source[index] === "_") {
      const end = source.indexOf(source[index], index + 1);
      if (end !== -1 && end > index + 1) {
        flushText();
        const emphasis = document.createElement("em");
        appendInline(emphasis, source.slice(index + 1, end), document);
        element.appendChild(emphasis);
        index = end + 1;
        continue;
      }
    }
    // Image or link
    if (source[index] === "!" && source.startsWith("![", index + 1)) {
      const parsed = parseLink(source, index + 1);
      if (parsed) {
        flushText();
        const img = document.createElement("img");
        if (isSafeUrl(parsed.href) && parsed.href.toLowerCase().startsWith("http")) {
          img.src = parsed.href;
        }
        img.alt = parsed.text;
        img.loading = "lazy";
        element.appendChild(img);
        index = parsed.end;
        continue;
      }
    }
    if (source[index] === "[") {
      const parsed = parseLink(source, index);
      if (parsed) {
        flushText();
        const anchor = document.createElement("a");
        if (isSafeUrl(parsed.href)) {
          anchor.href = parsed.href;
          anchor.rel = "noopener noreferrer nofollow";
          if (/^https?:/i.test(parsed.href)) anchor.target = "_blank";
        } else {
          // Unsafe target: render the text without a link.
          anchor.textContent = parsed.text;
          element.appendChild(anchor);
          index = parsed.end;
          continue;
        }
        anchor.textContent = parsed.text;
        element.appendChild(anchor);
        index = parsed.end;
        continue;
      }
    }
    buffer += source[index];
    index += 1;
  }
  flushText();
}

/** Parses [text](url) or ![alt](url) starting at the bracket. */
function parseLink(source, start) {
  if (source[start] !== "[" && !(source[start - 1] === "!")) return null;
  const closeBracket = source.indexOf("]", start);
  if (closeBracket === -1 || source[closeBracket + 1] !== "(") return null;
  const closeParen = source.indexOf(")", closeBracket + 2);
  if (closeParen === -1) return null;
  return {
    text: source.slice(start + 1, closeBracket),
    href: source.slice(closeBracket + 2, closeParen).trim(),
    end: closeParen + 1,
  };
}

/** Allow-lists link targets to http, https and mailto only. */
export function isSafeUrl(url) {
  return SAFE_LINK_RE.test(String(url || "").trim());
}