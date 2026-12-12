import { EditorView } from "@codemirror/view";

// The editor's look, from the kit's colour tokens only (ui.palette, P-UI-01):
// every colour is a CSS variable the generated theme defines, so the editor
// follows the palette. Accent marks the cursor, the selection, matches and
// the current statement; everything else is the neutral scale. This also
// overrides the colours CodeMirror's own base themes ship with.

const accentTint = (percent: number) => `color-mix(in srgb, var(--color-accent) ${percent}%, transparent)`;

const field = {
  height: "1.75rem",
  borderRadius: "0.375rem",
  border: "1px solid var(--color-border)",
  backgroundColor: "var(--color-surface)",
  color: "var(--color-foreground)",
  fontFamily: "var(--font-sans)",
  fontSize: "12px",
  padding: "0 0.5rem",
  margin: "0.125rem 0.25rem 0.125rem 0",
  outline: "none",
} as const;

export const sqlEditorTheme = EditorView.theme({
  "&": {
    backgroundColor: "var(--color-surface)",
    color: "var(--color-foreground)",
    fontSize: "13px",
    borderRadius: "0.375rem",
    border: "1px solid var(--color-border)",
  },
  "&.cm-focused": { outline: "none", borderColor: "var(--color-accent)" },
  ".cm-scroller": {
    fontFamily: "var(--font-mono)",
    lineHeight: "1.25rem",
    maxHeight: "min(32rem, 60vh)",
    overflow: "auto",
    borderRadius: "0.375rem",
  },
  ".cm-content, .cm-gutter": { minHeight: "10rem" },
  ".cm-content": { padding: "0.5rem 0", caretColor: "var(--color-accent)" },
  ".cm-line": { padding: "0 0.5rem" },
  ".cm-placeholder": { color: "var(--color-muted)" },

  // Cursor and selection: accent.
  ".cm-cursor, .cm-dropCursor": { borderLeftColor: "var(--color-accent)", borderLeftWidth: "2px" },
  ".cm-selectionBackground": { backgroundColor: "var(--color-subtle)" },
  "&.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": { backgroundColor: accentTint(18) },
  ".cm-content ::selection": { backgroundColor: accentTint(18) },
  ".cm-selectionMatch": { backgroundColor: "var(--color-accent-soft)" },
  ".cm-searchMatch": { backgroundColor: accentTint(14), outline: "1px solid var(--color-accent)" },
  ".cm-searchMatch.cm-searchMatch-selected": { backgroundColor: accentTint(30) },
  "&.cm-focused .cm-matchingBracket": { backgroundColor: accentTint(18), outline: "1px solid var(--color-accent)" },
  "&.cm-focused .cm-nonmatchingBracket": { backgroundColor: "transparent", outline: "1px solid var(--color-destructive)" },
  ".cm-specialChar": { color: "var(--color-destructive)" },
  ".cm-activeLine": { backgroundColor: "transparent" },

  // Gutters: line numbers on the subtle grey; the current statement's lines get an accent rule.
  ".cm-gutters": {
    backgroundColor: "var(--color-subtle)",
    color: "var(--color-muted)",
    borderRight: "1px solid var(--color-border)",
    borderTopLeftRadius: "0.375rem",
    borderBottomLeftRadius: "0.375rem",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    fontSize: "11px",
    padding: "0 0.5rem 0 0.375rem",
    minWidth: "2.25rem",
    borderLeft: "2px solid transparent",
    fontVariantNumeric: "tabular-nums",
  },
  ".cm-lineNumbers .cm-gutterElement.cm-sql-statement-line": { borderLeftColor: "var(--color-accent)", color: "var(--color-ink)" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--color-ink)" },
  ".cm-foldGutter .cm-gutterElement": { padding: "0 0.25rem", cursor: "pointer", color: "var(--color-muted)" },
  ".cm-foldGutter .cm-gutterElement:hover": { color: "var(--color-ink)" },
  ".cm-foldPlaceholder": {
    backgroundColor: "var(--color-accent-soft)",
    border: "1px solid var(--color-border)",
    color: "var(--color-accent-strong)",
    borderRadius: "0.25rem",
    padding: "0 0.25rem",
  },

  // Search panel (Cmd/Ctrl+F): kit inputs and buttons.
  ".cm-panels": { backgroundColor: "var(--color-subtle)", color: "var(--color-foreground)" },
  ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--color-border)" },
  ".cm-panels.cm-panels-bottom": { borderTop: "1px solid var(--color-border)" },
  ".cm-panel.cm-search": { padding: "0.375rem 2rem 0.375rem 0.5rem", fontFamily: "var(--font-sans)", fontSize: "12px" },
  ".cm-panel.cm-search label": { fontSize: "12px", color: "var(--color-muted)", marginRight: "0.5rem", whiteSpace: "nowrap" },
  ".cm-panel.cm-search input[type=checkbox]": { accentColor: "var(--color-accent)", marginRight: "0.25rem" },
  ".cm-panel.cm-search [name=close]": { color: "var(--color-muted)", fontSize: "16px", top: "0.25rem", right: "0.5rem" },
  ".cm-textfield": field,
  ".cm-textfield:focus": { borderColor: "var(--color-accent)" },
  ".cm-button": {
    ...field,
    backgroundImage: "none",
    cursor: "pointer",
    fontWeight: "500",
  },
  ".cm-button:hover": { backgroundColor: "var(--color-subtle)" },
  ".cm-button:active": { backgroundImage: "none", backgroundColor: "var(--color-accent-soft)" },

  // Completion list: the kit's popover (surface, border, pop shadow), accent-soft for the active row.
  ".cm-tooltip": {
    backgroundColor: "var(--color-surface)",
    border: "1px solid var(--color-border)",
    borderRadius: "0.375rem",
    boxShadow: "var(--shadow-pop)",
    color: "var(--color-foreground)",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul": {
    fontFamily: "var(--font-mono)",
    fontSize: "12px",
    width: "18rem",
    maxWidth: "calc(100vw - 2rem)",
    minWidth: "0",
    maxHeight: "14rem",
    padding: "0.25rem",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": {
    display: "flex",
    alignItems: "center",
    gap: "0.5rem",
    height: "1.75rem",
    padding: "0 0.5rem",
    borderRadius: "0.25rem",
    color: "var(--color-ink)",
    cursor: "default",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li:hover": { backgroundColor: "var(--color-subtle)" },
  ".cm-tooltip-autocomplete ul li[aria-selected], .cm-tooltip-autocomplete ul li[aria-selected]:hover": {
    backgroundColor: "var(--color-accent-soft)",
    color: "var(--color-ink)",
  },
  ".cm-tooltip-autocomplete-disabled ul li[aria-selected]": { backgroundColor: "var(--color-subtle)" },
  ".cm-completionLabel": { overflow: "hidden", textOverflow: "ellipsis" },
  ".cm-completionDetail": {
    marginLeft: "auto",
    maxWidth: "45%",
    flexShrink: "0",
    overflow: "hidden",
    textOverflow: "ellipsis",
    fontStyle: "normal",
    fontSize: "10px",
    color: "var(--color-muted)",
  },
  ".cm-completionMatchedText": { textDecoration: "none", fontWeight: "600" },
  ".cm-sql-completion-icon": { display: "inline-flex", flexShrink: "0", color: "var(--color-muted)" },
  ".cm-sql-completion-icon svg": { width: "0.875rem", height: "0.875rem" },
});
