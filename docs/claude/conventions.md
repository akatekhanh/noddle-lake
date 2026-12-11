# Conventions brief

Tier-2 reference. Read it when adding files or folders, naming things,
committing, or doing any UI work. Language- and framework-specific conventions
are added here once the matching ADR is accepted.

## Repository layout

- Every file or folder has one owner row in
  `contracts/architecture.yaml#ownership`. Don't add a top-level folder
  without one.
- `contracts/` holds the design as data (business-spec, openapi,
  architecture, JSON Schemas). No prose twin of a contract anywhere.
- `tests/test_spec.py` guards the contracts.
- `assets/diagrams/` holds generated diagrams (`.svg` plus the editable
  `.excalidraw`); regenerate them, don't hand-edit them.
- `docs/` holds only `docs/claude/` (conventions and the journal). Long-form
  plans and specs live in the PR or commit that ships them.
- `.local/` is gitignored: scratch notes, backups, private references.

## Backend code structure (Rust)

Lives in `contracts/architecture.yaml#code_structure` (ports and adapters,
P-LAYER-01, guarded). Read it before adding a module.

## Commits and branches

- Conventional commit subjects: `feat(scope): …`, `fix(scope): …`,
  `docs: …`, `chore: …`, `refactor(scope): …`, `test(scope): …`.
- `main` is always green. Work happens on feature branches and lands by PR.
- One commit per change set when Claude is asked to commit.

## UI principles

Framework-independent rules for the web UI.

- **Detail goes in a right-side slide-over.** Logs, run and task config, and
  other read-heavy detail open in a slide-over panel, not a centered modal and
  not an inline expansion.
- **One UI kit, compact style.** Every page is built from the shared
  components (page header, card, stat tile, status pill, toolbar, empty state,
  slide-over, button, input) and the shared color tokens. No one-off styling.
- **Colors** live in `contracts/architecture.yaml#ui` (monochrome, Noddle
  icon palette, P-UI-01, guarded). Never add a color outside `ui.palette`.
- **Dense metadata tables.** When a table has many sparse flags:
  - Render boolean flags as small chips under the name, only when true.
  - Make the long-text column the only flexible column: it wraps and is
    never truncated.
  - Keep six physical columns or fewer.
  - No horizontal scroll.
- **No AI clichés.** No emoji in the UI, no sparkle icons for AI features, no
  hype copy.
