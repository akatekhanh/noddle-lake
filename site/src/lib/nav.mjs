// The docs navigation comes from contracts/architecture.yaml#docs_site.nav,
// so the sidebar cannot drift from the contract: a page the contract names
// but the site lacks fails the build (Starlight rejects unknown slugs).
// Shared by astro.config.mjs and scripts/generate-reference.mjs.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parse } from 'yaml';

/** Repository root: the parent of site/ (npm scripts run inside site/). */
export const repoRoot = process.env.NODDLE_LAKE_ROOT ?? resolve(process.cwd(), '..');

export function readContract(name) {
  return parse(readFileSync(resolve(repoRoot, 'contracts', name), 'utf8'));
}

export function slugify(text) {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-|-$/g, '');
}

// Short URL folders for the long group titles; anything not listed is slugified.
const FOLDERS = {
  'Get started': 'get-started',
  Guides: 'guides',
  Develop: 'develop',
  'Release notes': 'release-notes',
  'Data engineering': 'data-engineering',
  'Data warehousing': 'data-warehousing',
  'OLTP databases': 'oltp',
  'Data governance with the catalog': 'governance',
  Administration: 'admin',
  'Security and compliance': 'security',
};

function folder(title) {
  return FOLDERS[title] ?? slugify(title);
}

/** Slug of a generated reference page, e.g. "reference/generated/rest-api". */
export function generatedSlug(docsSite, pageName) {
  const dir = docsSite.generated_dir.replace(/^site\/src\/content\/docs\//, '');
  return `${dir}/${slugify(pageName)}`;
}

function section(docsSite, entry) {
  if (entry.section === 'Reference') {
    return entry.pages.map((page) => ({ label: page, slug: generatedSlug(docsSite, page) }));
  }
  const base = folder(entry.section);
  if (entry.groups) {
    return entry.groups.map((group) => ({
      label: group.title,
      items: group.pages.map((page) => ({
        label: page,
        slug: `${base}/${folder(group.title)}/${slugify(page)}`,
      })),
    }));
  }
  return entry.pages.map((page) => ({ label: page, slug: `${base}/${slugify(page)}` }));
}

/** Starlight sidebar: one top-level group per contract section. */
export function sidebarFromContract() {
  const docsSite = readContract('architecture.yaml').docs_site;
  return docsSite.nav.map((entry) => ({ label: entry.section, items: section(docsSite, entry) }));
}
