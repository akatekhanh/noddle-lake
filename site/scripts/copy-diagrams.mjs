// Copies the diagrams (docs_site.diagrams_from) into public/diagrams/, which
// is gitignored, so the SVGs live in git once, under assets/diagrams.
// The copies are recolored onto ui.palette (P-UI-01): the site is a web root
// and may show no color outside the palette. A color with no mapping stops
// the build, so a redrawn diagram cannot slip an off-palette color through.
import { mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { readContract, repoRoot } from '../src/lib/nav.mjs';

const architecture = readContract('architecture.yaml');
const palette = architecture.ui.palette;
const source = resolve(repoRoot, architecture.docs_site.diagrams_from);
const target = resolve(process.cwd(), 'public', 'diagrams');

// Excalidraw default colors -> palette token names.
const RECOLOR = {
  '#1e1e1e': 'foreground',
  '#1971c2': 'foreground',
  '#2f9e44': 'muted',
  '#868e96': 'muted',
  '#6741d9': 'ochre_deep',
  '#e8590c': 'ochre',
  '#e03131': 'destructive',
  '#e7f5ff': 'parchment',
  '#ebfbee': 'parchment',
  '#f3f0ff': 'parchment',
  '#fff4e6': 'parchment',
  '#fff5f5': 'parchment',
  '#f1f3f5': 'parchment',
  '#ffffff': 'background',
  '#fff': 'background',
};

const HEX = /#[0-9A-Fa-f]{6}\b|#[0-9A-Fa-f]{3}\b/g;
const allowed = new Set(Object.values(palette).map((value) => value.toLowerCase()));

function recolor(name, svg) {
  return svg.replace(HEX, (match) => {
    const lower = match.toLowerCase();
    if (allowed.has(lower)) return match;
    const token = RECOLOR[lower];
    if (!token || !palette[token]) {
      throw new Error(`${name}: color ${match} has no palette mapping in scripts/copy-diagrams.mjs`);
    }
    return palette[token];
  });
}

rmSync(target, { recursive: true, force: true });
mkdirSync(target, { recursive: true });
const files = readdirSync(source).filter((file) => file.endsWith('.svg'));
for (const file of files) {
  const svg = readFileSync(join(source, file), 'utf8');
  writeFileSync(join(target, file), recolor(file, svg));
}
console.log(`copy-diagrams: ${files.length} diagrams -> public/diagrams (recolored to ui.palette)`);
