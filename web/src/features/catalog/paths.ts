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

/** Kinds of schema objects that open on the object route with ?type= (tables have none). */
export type ObjectKind = "volume" | "function" | "model";

export const OBJECT_KINDS: readonly ObjectKind[] = ["volume", "function", "model"];

/** Volumes, functions and models each have their own namespace, so the kind travels as ?type=. */
export function objectPath(root: string, catalog: string, schema: string, name: string, kind: ObjectKind): string {
  return `${catalogPath(root, catalog, schema, name)}?type=${kind}`;
}

export function objectKind(raw: string | string[] | undefined): ObjectKind | null {
  return typeof raw === "string" && (OBJECT_KINDS as readonly string[]).includes(raw) ? (raw as ObjectKind) : null;
}
