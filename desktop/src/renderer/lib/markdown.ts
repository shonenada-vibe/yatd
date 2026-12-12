export type MarkdownInline =
  | { type: "text"; text: string }
  | { type: "code"; text: string }
  | { type: "bold"; children: MarkdownInline[] }
  | { type: "italic"; children: MarkdownInline[] }
  | { type: "strike"; children: MarkdownInline[] }
  | { type: "link"; label: string; url: string };

export interface MarkdownListItem {
  checked?: boolean;
  inlines: MarkdownInline[];
}

export type MarkdownBlock =
  | { type: "heading"; level: 1 | 2 | 3 | 4; inlines: MarkdownInline[] }
  | { type: "code"; lang?: string; content: string }
  | { type: "blockquote"; lines: MarkdownInline[][] }
  | { type: "ul"; items: MarkdownListItem[] }
  | { type: "ol"; items: MarkdownInline[][] }
  | { type: "hr" }
  | { type: "paragraph"; lines: MarkdownInline[][] };

const SAFE_URL_RE = /^https?:\/\/[^\s<>()]+(?:\([^\s<>()]*\)[^\s<>()]*)*$/i;
const BARE_URL_RE = /^https?:\/\/[A-Za-z0-9\-._~:/?#[\]@!$&()*+,;=%]+/i;
const TRAILING_PUNCT_RE = /[.,;:!?)\]}>。，；：！？）】》」』、]+$/;

export function isSafeHttpUrl(url: string): boolean {
  const trimmed = url.trim();
  return /^https?:\/\/\S+$/i.test(trimmed);
}

function splitTrailingUrlPunctuation(raw: string): { url: string; trailing: string } {
  let url = raw;
  let trailing = "";
  while (url.length > 0) {
    const match = url.match(TRAILING_PUNCT_RE);
    if (!match) break;
    const ch = url[url.length - 1];
    if (ch === ")") {
      const opens = (url.match(/\(/g) ?? []).length;
      const closes = (url.match(/\)/g) ?? []).length;
      if (closes <= opens) break;
    }
    url = url.slice(0, -1);
    trailing = ch + trailing;
  }
  return { url, trailing };
}

function pushText(out: MarkdownInline[], text: string): void {
  if (!text) return;
  const prev = out[out.length - 1];
  if (prev && prev.type === "text") {
    prev.text += text;
  } else {
    out.push({ type: "text", text });
  }
}

export function parseInlines(input: string): MarkdownInline[] {
  const out: MarkdownInline[] = [];
  let i = 0;

  while (i < input.length) {
    // Escaped punctuation (e.g. \* \[)
    if (input[i] === "\\" && i + 1 < input.length && /[\\`*_~[\]()#+-]/.test(input[i + 1])) {
      pushText(out, input[i + 1]);
      i += 2;
      continue;
    }

    // Inline code `...`
    if (input[i] === "`") {
      const end = input.indexOf("`", i + 1);
      if (end > i + 1) {
        out.push({ type: "code", text: input.slice(i + 1, end) });
        i = end + 1;
        continue;
      }
    }

    // Markdown link [label](url) with balanced parentheses
    if (input[i] === "[") {
      const closeBracket = input.indexOf("]", i + 1);
      if (closeBracket > i && input[closeBracket + 1] === "(") {
        let depth = 1;
        let p = closeBracket + 2;
        let closeParen = -1;
        while (p < input.length) {
          if (input[p] === "(") depth += 1;
          else if (input[p] === ")") {
            depth -= 1;
            if (depth === 0) {
              closeParen = p;
              break;
            }
          }
          p += 1;
        }
        if (closeParen > closeBracket + 2) {
          const label = input.slice(i + 1, closeBracket);
          const rawUrl = input.slice(closeBracket + 2, closeParen).trim();
          if (isSafeHttpUrl(rawUrl) && SAFE_URL_RE.test(rawUrl)) {
            out.push({ type: "link", label: label || rawUrl, url: rawUrl });
          } else {
            pushText(out, label);
          }
          i = closeParen + 1;
          continue;
        }
      }
    }

    // Bare http(s):// URL
    if (
      (input[i] === "h" || input[i] === "H") &&
      (input.startsWith("http://", i) ||
        input.startsWith("https://", i) ||
        input.slice(i, i + 8).toLowerCase() === "https://" ||
        input.slice(i, i + 7).toLowerCase() === "http://")
    ) {
      const rest = input.slice(i);
      const match = rest.match(BARE_URL_RE);
      if (match) {
        const { url, trailing } = splitTrailingUrlPunctuation(match[0]);
        if (isSafeHttpUrl(url)) {
          out.push({ type: "link", label: url, url });
          if (trailing) pushText(out, trailing);
          i += match[0].length;
          continue;
        }
      }
    }

    // Bold **...** or __...__
    if (
      (input.startsWith("**", i) || input.startsWith("__", i)) &&
      input.length >= i + 4
    ) {
      const delim = input.slice(i, i + 2);
      const end = input.indexOf(delim, i + 2);
      if (end > i + 2) {
        out.push({ type: "bold", children: parseInlines(input.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }

    // Strikethrough ~~...~~
    if (input.startsWith("~~", i) && input.length >= i + 4) {
      const end = input.indexOf("~~", i + 2);
      if (end > i + 2) {
        out.push({ type: "strike", children: parseInlines(input.slice(i + 2, end)) });
        i = end + 2;
        continue;
      }
    }

    // Italic *...*
    if (input[i] === "*" && input[i + 1] !== "*") {
      const end = input.indexOf("*", i + 1);
      if (end > i + 1 && !/\s/.test(input[i + 1]) && !/\s/.test(input[end - 1])) {
        out.push({ type: "italic", children: parseInlines(input.slice(i + 1, end)) });
        i = end + 1;
        continue;
      }
    }

    pushText(out, input[i]);
    i += 1;
  }

  return out;
}

const HEADING_RE = /^(#{1,4})\s+(.+)$/;
const FENCE_RE = /^(`{3,}|~{3,})\s*(.*)$/;
const HR_RE = /^(?:-\s*){3,}$|^(?:\*\s*){3,}$|^(?:_\s*){3,}$/;
const UL_RE = /^[-*+]\s+(.*)$/;
const CHECKBOX_RE = /^\[( |x|X)\]\s+(.*)$/;
const OL_RE = /^\d+\.\s+(.*)$/;
const QUOTE_RE = /^>\s?(.*)$/;

function isBlockStart(trimmed: string): boolean {
  return (
    FENCE_RE.test(trimmed) ||
    HEADING_RE.test(trimmed) ||
    HR_RE.test(trimmed) ||
    UL_RE.test(trimmed) ||
    OL_RE.test(trimmed) ||
    QUOTE_RE.test(trimmed)
  );
}

export function parseMarkdown(source: string): MarkdownBlock[] {
  const normalized = source.replace(/\r\n?/g, "\n");
  if (!normalized.trim()) return [];

  const lines = normalized.split("\n");
  const blocks: MarkdownBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const rawLine = lines[i];
    const trimmed = rawLine.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // Fenced code block
    const fenceMatch = trimmed.match(FENCE_RE);
    if (fenceMatch) {
      const fenceChar = fenceMatch[1][0];
      const fenceLen = fenceMatch[1].length;
      const lang = fenceMatch[2].trim() || undefined;
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length) {
        const candidate = lines[i].trim();
        if (
          candidate.startsWith(fenceChar.repeat(fenceLen)) &&
          candidate.replace(new RegExp(`^${fenceChar}+`), "").trim() === ""
        ) {
          i += 1;
          break;
        }
        codeLines.push(lines[i]);
        i += 1;
      }
      blocks.push({ type: "code", lang, content: codeLines.join("\n") });
      continue;
    }

    // Heading (# .. ####)
    const headingMatch = trimmed.match(HEADING_RE);
    if (headingMatch) {
      const level = headingMatch[1].length as 1 | 2 | 3 | 4;
      blocks.push({ type: "heading", level, inlines: parseInlines(headingMatch[2].trim()) });
      i += 1;
      continue;
    }

    // Horizontal rule
    if (HR_RE.test(trimmed)) {
      blocks.push({ type: "hr" });
      i += 1;
      continue;
    }

    // Blockquote (> ...)
    if (QUOTE_RE.test(trimmed)) {
      const quoteLines: MarkdownInline[][] = [];
      while (i < lines.length) {
        const qm = lines[i].trim().match(QUOTE_RE);
        if (!qm) break;
        quoteLines.push(parseInlines(qm[1]));
        i += 1;
      }
      blocks.push({ type: "blockquote", lines: quoteLines });
      continue;
    }

    // Unordered list (- / * / + with optional [ ] / [x])
    if (UL_RE.test(trimmed)) {
      const items: MarkdownListItem[] = [];
      while (i < lines.length) {
        const ulm = lines[i].trim().match(UL_RE);
        if (!ulm) break;
        const body = ulm[1];
        const cb = body.match(CHECKBOX_RE);
        if (cb) {
          items.push({
            checked: cb[1].toLowerCase() === "x",
            inlines: parseInlines(cb[2]),
          });
        } else {
          items.push({ inlines: parseInlines(body) });
        }
        i += 1;
      }
      blocks.push({ type: "ul", items });
      continue;
    }

    // Ordered list (1. ...)
    if (OL_RE.test(trimmed)) {
      const items: MarkdownInline[][] = [];
      while (i < lines.length) {
        const olm = lines[i].trim().match(OL_RE);
        if (!olm) break;
        items.push(parseInlines(olm[1]));
        i += 1;
      }
      blocks.push({ type: "ol", items });
      continue;
    }

    // Paragraph (preserve soft line breaks)
    const paraLines: MarkdownInline[][] = [];
    while (i < lines.length) {
      const lineTrimmed = lines[i].trim();
      if (!lineTrimmed || (paraLines.length > 0 && isBlockStart(lineTrimmed))) {
        break;
      }
      paraLines.push(parseInlines(lines[i]));
      i += 1;
    }
    if (paraLines.length > 0) {
      blocks.push({ type: "paragraph", lines: paraLines });
    }
  }

  return blocks;
}
