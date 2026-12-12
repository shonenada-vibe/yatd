import React, { useMemo } from "react";

import {
  type MarkdownBlock,
  type MarkdownInline,
  parseMarkdown,
} from "../lib/markdown";

interface MarkdownViewProps {
  content: string;
  onOpenLink?: (url: string) => void;
}

function renderInlines(
  inlines: MarkdownInline[],
  onOpenLink?: (url: string) => void,
): React.ReactNode[] {
  return inlines.map((node, idx) => {
    switch (node.type) {
      case "text":
        return <React.Fragment key={idx}>{node.text}</React.Fragment>;
      case "code":
        return (
          <code key={idx} className="md-inline-code">
            {node.text}
          </code>
        );
      case "bold":
        return <strong key={idx}>{renderInlines(node.children, onOpenLink)}</strong>;
      case "italic":
        return <em key={idx}>{renderInlines(node.children, onOpenLink)}</em>;
      case "strike":
        return <del key={idx}>{renderInlines(node.children, onOpenLink)}</del>;
      case "link":
        return (
          <a
            key={idx}
            href={node.url}
            className="md-link"
            title={node.url}
            onClick={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpenLink?.(node.url);
            }}
          >
            {node.label}
          </a>
        );
    }
  });
}

function renderLinesWithBreaks(
  lines: MarkdownInline[][],
  onOpenLink?: (url: string) => void,
): React.ReactNode[] {
  return lines.map((line, idx) => (
    <React.Fragment key={idx}>
      {idx > 0 && <br />}
      {renderInlines(line, onOpenLink)}
    </React.Fragment>
  ));
}

function renderBlock(
  block: MarkdownBlock,
  idx: number,
  onOpenLink?: (url: string) => void,
): React.ReactNode {
  switch (block.type) {
    case "heading": {
      const Tag = (`h${block.level}` as "h1" | "h2" | "h3" | "h4");
      return (
        <Tag key={idx} className={`md-h${block.level}`}>
          {renderInlines(block.inlines, onOpenLink)}
        </Tag>
      );
    }
    case "code":
      return (
        <pre key={idx} className="md-code-block" data-lang={block.lang || undefined}>
          <code>{block.content}</code>
        </pre>
      );
    case "blockquote":
      return (
        <blockquote key={idx} className="md-blockquote">
          {renderLinesWithBreaks(block.lines, onOpenLink)}
        </blockquote>
      );
    case "ul":
      return (
        <ul key={idx} className="md-list">
          {block.items.map((item, itemIdx) => (
            <li
              key={itemIdx}
              className={item.checked !== undefined ? "md-task-item" : undefined}
            >
              {item.checked !== undefined && (
                <span className={`md-task-box ${item.checked ? "checked" : ""}`}>
                  {item.checked ? "✓" : ""}
                </span>
              )}
              <span>{renderInlines(item.inlines, onOpenLink)}</span>
            </li>
          ))}
        </ul>
      );
    case "ol":
      return (
        <ol key={idx} className="md-list md-ol">
          {block.items.map((item, itemIdx) => (
            <li key={itemIdx}>{renderInlines(item, onOpenLink)}</li>
          ))}
        </ol>
      );
    case "hr":
      return <hr key={idx} className="md-hr" />;
    case "paragraph":
      return (
        <p key={idx} className="md-p">
          {renderLinesWithBreaks(block.lines, onOpenLink)}
        </p>
      );
  }
}

export function MarkdownView({ content, onOpenLink }: MarkdownViewProps) {
  const blocks = useMemo(() => parseMarkdown(content), [content]);

  if (blocks.length === 0) {
    return null;
  }

  return <div className="md-body">{blocks.map((b, i) => renderBlock(b, i, onOpenLink))}</div>;
}
