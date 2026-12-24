import type { ReactNode } from 'react';

/**
 * Light markdown for hand messages: bold, italics, inline code, short lists,
 * and links shown as plain readable text. Any stray `*`, `**` or backtick is
 * removed so raw markers never show on screen.
 */

type Block =
  | { type: 'p'; lines: string[] }
  | { type: 'ul'; items: string[] }
  | { type: 'ol'; items: string[] }
  | { type: 'code'; lines: string[] };

function parseBlocks(input: string): Block[] {
  const lines = input.replace(/\r\n?/g, '\n').split('\n');
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const raw = lines[i];
    const line = raw.trim();
    if (!line) {
      i += 1;
      continue;
    }
    if (/^(```|~~~)/.test(line)) {
      const fence = line.slice(0, 3);
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith(fence)) {
        codeLines.push(lines[i]);
        i += 1;
      }
      i += 1;
      blocks.push({ type: 'code', lines: codeLines });
      continue;
    }
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(line)) {
      i += 1;
      continue;
    }
    if (/^[-*•]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*•]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*•]\s+/, ''));
        i += 1;
      }
      blocks.push({ type: 'ul', items });
      continue;
    }
    if (/^\d+[.)]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+[.)]\s+/, ''));
        i += 1;
      }
      blocks.push({ type: 'ol', items });
      continue;
    }
    if (/^#{1,6}\s+/.test(line)) {
      blocks.push({ type: 'p', lines: [line.replace(/^#{1,6}\s+/, '')] });
      i += 1;
      continue;
    }
    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !/^(```|~~~)/.test(lines[i].trim()) &&
      !/^\s*[-*•]\s+/.test(lines[i]) &&
      !/^\s*\d+[.)]\s+/.test(lines[i]) &&
      !/^#{1,6}\s+/.test(lines[i].trim())
    ) {
      para.push(lines[i].trim().replace(/^>\s?/, ''));
      i += 1;
    }
    if (para.length) blocks.push({ type: 'p', lines: para });
  }
  return blocks;
}

function cleanPlain(text: string): string {
  // No raw markdown markers survive in plain text.
  return text.replace(/\*+/g, '').replace(/`+/g, '');
}

function withMentions(text: string, key: string): ReactNode[] {
  const parts = cleanPlain(text).split(/(@[A-Za-z0-9][A-Za-z0-9_-]*)/g);
  return parts.map((part, index) =>
    part.startsWith('@') && part.length > 1 ? (
      <span className="mention" key={`${key}-m${index}`}>
        {part}
      </span>
    ) : (
      <span key={`${key}-t${index}`}>{part}</span>
    ),
  );
}

function renderInline(text: string, keyPrefix: string): ReactNode[] {
  const out: ReactNode[] = [];
  const pattern = /\[([^\]\n]+)\]\(([^)\s]+)\)|`([^`\n]+)`|\*\*([^*\n]+)\*\*|\*([^*\n]+)\*/g;
  let last = 0;
  let match: RegExpExecArray | null;
  let n = 0;
  while ((match = pattern.exec(text)) !== null) {
    if (match.index > last) {
      out.push(...withMentions(text.slice(last, match.index), `${keyPrefix}-p${n++}`));
    }
    if (match[1] !== undefined && match[2] !== undefined) {
      const label = match[1];
      const url = match[2];
      out.push(
        <span className="md-link" key={`${keyPrefix}-l${n++}`}>
          {label}
          {url && url !== label && !label.includes(url) ? <span className="md-link__url"> ({url})</span> : null}
        </span>,
      );
    } else if (match[3] !== undefined) {
      out.push(
        <code className="md-code" key={`${keyPrefix}-c${n++}`}>
          {match[3]}
        </code>,
      );
    } else if (match[4] !== undefined) {
      out.push(
        <strong key={`${keyPrefix}-b${n++}`}>{withMentions(match[4], `${keyPrefix}-bi${n}`)}</strong>,
      );
    } else if (match[5] !== undefined) {
      out.push(<em key={`${keyPrefix}-i${n++}`}>{withMentions(match[5], `${keyPrefix}-ii${n}`)}</em>);
    }
    last = match.index + match[0].length;
  }
  if (last < text.length) {
    out.push(...withMentions(text.slice(last), `${keyPrefix}-p${n++}`));
  }
  return out;
}

export function HandMarkdown({ text }: { text: string }) {
  const blocks = parseBlocks(text);
  return (
    <div className="md">
      {blocks.map((block, bi) => {
        if (block.type === 'code') {
          return (
            <pre className="md-codeblock" key={`b${bi}`}>
              {block.lines.join('\n')}
            </pre>
          );
        }
        if (block.type === 'ul' || block.type === 'ol') {
          const List = block.type === 'ul' ? 'ul' : 'ol';
          return (
            <List className="md-list" key={`b${bi}`}>
              {block.items.map((item, ii) => (
                <li key={`i${ii}`}>{renderInline(item, `b${bi}i${ii}`)}</li>
              ))}
            </List>
          );
        }
        return (
          <p key={`b${bi}`}>
            {block.lines.map((line, li) => (
              <span key={`l${li}`}>
                {li > 0 ? <br /> : null}
                {renderInline(line, `b${bi}l${li}`)}
              </span>
            ))}
          </p>
        );
      })}
    </div>
  );
}
