// Per-page navigation (docs_site.page_anatomy): the top-nav sections, the
// breadcrumb trail, and a sidebar narrowed to the current section, the way
// docs.databricks.com shows one section's tree at a time.
import { defineRouteMiddleware, type StarlightRouteData } from '@astrojs/starlight/route-data';

type Entry = StarlightRouteData['sidebar'][number];

function firstHref(entries: Entry[]): string | undefined {
  for (const entry of entries) {
    if (entry.type === 'link') return entry.href;
    const nested = firstHref(entry.entries);
    if (nested) return nested;
  }
  return undefined;
}

/** Labels from the top of the sidebar down to the current page, or null. */
function trailTo(entries: Entry[]): Entry[] | null {
  for (const entry of entries) {
    if (entry.type === 'link') {
      if (entry.isCurrent) return [entry];
      continue;
    }
    const below = trailTo(entry.entries);
    if (below) return [entry, ...below];
  }
  return null;
}

export const onRequest = defineRouteMiddleware((context) => {
  const route = context.locals.starlightRoute;
  const full = route.sidebar;
  const trail = trailTo(full) ?? [];
  const currentSection = trail[0];

  const sections: NoddleNavSection[] = [];
  for (const entry of full) {
    if (entry.type !== 'group') continue;
    sections.push({
      label: entry.label,
      href: firstHref(entry.entries) ?? '/',
      current: entry === currentSection,
    });
  }

  const crumbs: NoddleNavCrumb[] = [{ label: 'Docs', href: '/' }];
  trail.forEach((entry, index) => {
    if (index === trail.length - 1) return;
    const href = index === 0 && entry.type === 'group' ? firstHref(entry.entries) : undefined;
    crumbs.push({ label: entry.label, href });
  });
  context.locals.noddleNav = { sections, trail: crumbs };

  if (currentSection && currentSection.type === 'group') {
    route.sidebar = currentSection.entries;
  }
});
