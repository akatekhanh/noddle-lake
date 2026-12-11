"use client";

import { useCallback } from "react";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";

/** Link to a catalog, schema or table in the catalog explorer; null for the metastore. */
export function useSecurableHref() {
  const catalogHref = useCatalogHref();
  return useCallback(
    (type: string, fullName: string): string | null => {
      const [catalog, schema, table] = fullName.split(".");
      if (type === "catalog" && catalog) return catalogHref(catalog);
      if (type === "schema" && catalog && schema) return catalogHref(catalog, schema);
      if (type === "table" && catalog && schema && table) return catalogHref(catalog, schema, table);
      return null;
    },
    [catalogHref],
  );
}
