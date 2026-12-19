"use client";

import { useParams, useRouter, useSearchParams } from "next/navigation";
import { useState, type ReactNode } from "react";
import { decodeSegment, objectKind } from "../paths";
import { CatalogTree } from "../tree/catalog-tree";
import type { SelectedPath } from "../tree/tree-shell";
import { TreeSheet } from "../tree/tree-sheet";

/**
 * Full-bleed catalog workbench: tree pane (sticky, own scroll) and detail
 * pane (scrolls with <main>). Below md the tree opens in a sheet.
 */
export function CatalogExplorer({ children }: { children: ReactNode }) {
  const params = useParams<{ catalog?: string; schema?: string; table?: string }>();
  const router = useRouter();
  const search = useSearchParams();
  const [drawer, setDrawer] = useState(false);
  const selected: SelectedPath = {
    catalog: decodeSegment(params.catalog),
    schema: decodeSegment(params.schema),
    table: decodeSegment(params.table),
    // Volumes, functions and models share the object route; ?type= names the kind.
    kind: params.table ? objectKind(search.get("type") ?? undefined) : null,
  };
  const navigate = (href: string) => {
    setDrawer(false);
    router.push(href);
  };

  return (
    <div className="flex min-h-full">
      <aside aria-label="Catalog browser pane" className="hidden w-76 shrink-0 border-r border-border bg-surface md:block">
        <div className="sticky top-0 h-[calc(100dvh-var(--spacing-topbar))] overflow-y-auto">
          <div className="flex h-10 items-center border-b border-border px-3">
            <h2 className="text-body font-semibold text-ink">Catalog explorer</h2>
          </div>
          <CatalogTree selected={selected} navigate={navigate} />
        </div>
      </aside>
      <div className="min-w-0 flex-1 px-4 py-5 sm:px-6">
        <div className="mb-3 md:hidden">
          <TreeSheet open={drawer} onOpenChange={setDrawer} title="Browse catalog">
            <CatalogTree selected={selected} navigate={navigate} />
          </TreeSheet>
        </div>
        {children}
      </div>
    </div>
  );
}
