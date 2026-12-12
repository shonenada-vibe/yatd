import { describe, expect, it } from "vitest";

import { isSafeHttpUrl, parseInlines, parseMarkdown } from "./markdown";

describe("markdown parser", () => {
  it("parses headings, lists, checkboxes, quotes, code fences, and hr", () => {
    const src = [
      "## Summary",
      "- [x] Deploy `worker`",
      "- [ ] Verify **VLM** config",
      "",
      "1. Step one",
      "2. Step two",
      "",
      "> Blocked on API key",
      "",
      "```ts",
      "const ok = true;",
      "```",
      "",
      "---",
    ].join("\n");

    const blocks = parseMarkdown(src);
    expect(blocks.map((b) => b.type)).toEqual([
      "heading",
      "ul",
      "ol",
      "blockquote",
      "code",
      "hr",
    ]);

    expect(blocks[0]).toEqual({
      type: "heading",
      level: 2,
      inlines: [{ type: "text", text: "Summary" }],
    });
    expect(blocks[1]).toEqual({
      type: "ul",
      items: [
        {
          checked: true,
          inlines: [
            { type: "text", text: "Deploy " },
            { type: "code", text: "worker" },
          ],
        },
        {
          checked: false,
          inlines: [
            { type: "text", text: "Verify " },
            { type: "bold", children: [{ type: "text", text: "VLM" }] },
            { type: "text", text: " config" },
          ],
        },
      ],
    });
    expect(blocks[4]).toEqual({
      type: "code",
      lang: "ts",
      content: "const ok = true;",
    });
  });

  it("parses inline formatting, markdown links, bare urls, and rejects unsafe schemes", () => {
    expect(parseInlines("See [PR #1210](https://github.com/org/repo/pull/1210) *now* ~~old~~")).toEqual([
      { type: "text", text: "See " },
      { type: "link", label: "PR #1210", url: "https://github.com/org/repo/pull/1210" },
      { type: "text", text: " " },
      { type: "italic", children: [{ type: "text", text: "now" }] },
      { type: "text", text: " " },
      { type: "strike", children: [{ type: "text", text: "old" }] },
    ]);

    expect(parseInlines("访问 https://by.linkseeai.com/path_(1)，已完成。")).toEqual([
      { type: "text", text: "访问 " },
      { type: "link", label: "https://by.linkseeai.com/path_(1)", url: "https://by.linkseeai.com/path_(1)" },
      { type: "text", text: "，已完成。" },
    ]);

    expect(parseInlines("Ignore [xss](javascript:alert(1))")).toEqual([
      { type: "text", text: "Ignore xss" },
    ]);
    expect(isSafeHttpUrl("https://example.com")).toBe(true);
    expect(isSafeHttpUrl("javascript:alert(1)")).toBe(false);
  });
});
