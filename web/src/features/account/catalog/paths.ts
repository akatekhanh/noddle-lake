/** Account console page of one metastore. */
export function metastoreHref(id: string): string {
  return `/account/catalog/${encodeURIComponent(id)}`;
}
