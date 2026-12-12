"use client";

import { useParams, useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { decodeSegment, type CatalogPath } from "../paths";
import { CatalogTree } from "../tree/catalog-tree";
import { TreeSheet } from "../tree/tree-sheet";

/**
 * Full-bleed catalog workbench: tree pane (sticky, own scroll) and detail
 * pane (scrolls with <main>). Below md the tree opens in a sheet.
 */
export function CatalogExplorer({ children }: { children: ReactNode }) {
  const params = useParams<{ catalog?: string; schema?: string; table?: string }>();
  const router = useRouter();
  const [drawer, setDrawer] = useState(false);
  const selected: CatalogPath = {
    catalog: decodeSegment(params.catalog),
    schema: decodeSegment(params.schema),
    table: decodeSegment(params.table),
  };
  const navigate = (href: string) => {
    setDrawer(false);
    router.push(href);
  };

  return (
    <div className="flex min-h-full">
      <aside aria-label="Catalog browser pane" className="hidden w-72 shrink-0 border-r border-border bg-subtle md:block">
        <div className="sticky top-0 h-dvh overflow-y-auto">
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
