"use client";

import { useRouter } from "next/navigation";
import { useState } from "react";
import { CatalogTree } from "@/features/catalog/tree/catalog-tree";
import { TreeSheet } from "@/features/catalog/tree/tree-sheet";

type Props = { onInsert: (text: string) => void };

function Header() {
  return (
    <div className="border-b border-border px-3 py-2">
      <h2 className="text-[13px] font-semibold text-ink">Catalog</h2>
      <p className="text-[11px] text-muted">Click to expand; Insert or double-click puts a name at the cursor.</p>
    </div>
  );
}

/**
 * The SQL editor's side panel: the shared catalog tree in sql mode (columns
 * under tables, Insert at the cursor, Open in Catalog explorer). A sticky
 * column from md up; on phones a "Browse catalog" sheet that closes after
 * an insert.
 */
export function SchemaBrowser({ onInsert }: Props) {
  const router = useRouter();
  const [sheet, setSheet] = useState(false);
  return (
    <>
      <section aria-label="Schema browser" className="hidden md:block">
        <Header />
        <CatalogTree mode="sql" navigate={(href) => router.push(href)} onInsert={onInsert} />
      </section>
      <div className="px-4 pt-3 md:hidden">
        <TreeSheet open={sheet} onOpenChange={setSheet} title="Catalog">
          <CatalogTree
            mode="sql"
            navigate={(href) => router.push(href)}
            onInsert={(text) => {
              setSheet(false);
              onInsert(text);
            }}
          />
        </TreeSheet>
      </div>
    </>
  );
}
