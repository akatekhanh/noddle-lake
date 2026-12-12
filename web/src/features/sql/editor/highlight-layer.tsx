import { forwardRef, memo } from "react";
import type { Token, TokenType } from "./sql-lexer";

// The coloured copy of the editor text drawn under the transparent
// textarea. Colours come from ui.palette only (P-UI-01): keywords accent,
// literals and functions accent-strong, comments and operators muted, names
// ink. Colour only - weight and style would shift the monospace columns.
const CLASS: Record<TokenType, string> = {
  keyword: "text-accent",
  function: "text-accent-strong",
  string: "text-accent-strong",
  number: "text-accent-strong",
  param: "text-accent",
  comment: "text-muted",
  operator: "text-muted",
  punct: "text-muted",
  ident: "text-ink",
  quoted: "text-ink",
  space: "",
};

type Props = { tokens: Token[]; className: string };

/** Highlighted text, aria-hidden (the textarea above is what assistive tech reads). */
export const HighlightLayer = memo(
  forwardRef<HTMLPreElement, Props>(function HighlightLayer({ tokens, className }, ref) {
    return (
      <pre ref={ref} aria-hidden className={className}>
        {tokens.map((token) =>
          token.type === "space" ? (
            token.text
          ) : (
            <span key={token.start} className={CLASS[token.type]}>
              {token.text}
            </span>
          ),
        )}
        {/* Keeps a trailing empty line as tall as the textarea's. */}
        {"\n"}
      </pre>
    );
  }),
);
