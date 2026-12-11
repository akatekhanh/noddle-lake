// Catalog routes: /w/<workspace>/catalog/<catalog>/<schema>/<table>. Primary
// identity is in the path; tabs and drawers are query params (?tab=, ?drawer=).
// Components use useCatalogHref(), which knows the workspace root.

export type CatalogPath = { catalog?: string; schema?: string; table?: string };

export function catalogPath(root: string, catalog?: string, schema?: string, table?: string): string {
  const parts = [catalog, schema, table].filter((part): part is string => Boolean(part));
  return [`${root}/catalog`, ...parts.map(encodeURIComponent)].join("/");
}

export function decodeSegment(segment: string | string[] | undefined): string | undefined {
  if (typeof segment !== "string") return undefined;
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

export function fullName(...parts: string[]): string {
  return parts.join(".");
}
