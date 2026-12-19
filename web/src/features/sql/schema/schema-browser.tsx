"use client";

import { Info } from "lucide-react";
import { useRouter } from "next/navigation";
import { useState } from "react";
import { Hint } from "@/components/patterns";
import { TreeSheet } from "@/features/catalog/tree/tree-sheet";
import { SqlTree } from "./sql-tree";

type Props = {
  onInsert: (text: string) => void;
  /** Opens a new query tab reading a table (`select * from`). */
  onQuery?: (fullName: string) => void;
};

function Header() {
  return (
    <div className="flex h-10 items-center gap-2 border-b border-border px-3">
      <h2 className="text-body font-semibold text-ink">Catalog</h2>
      <Hint label="Click to expand; Insert or double-click puts a name at the cursor. A lock marks data you may not read.">
        <span tabIndex={0} aria-label="How the catalog panel works" role="img" className="inline-flex rounded text-muted hover:text-ink">
          <Info aria-hidden className="size-3.5" />
        </span>
      </Hint>
    </div>
  );
}

/**
 * The SQL editor's side panel: the catalog tree with access cues (columns
 * under tables, Insert at the cursor, Query a table in a new tab, Open in
 * Catalog explorer; browse-only and no-SELECT objects locked). A sticky
 * column from md up; on phones a "Browse catalog" sheet that closes after
 * an insert or a query.
 */
export function SchemaBrowser({ onInsert, onQuery }: Props) {
  const router = useRouter();
  const [sheet, setSheet] = useState(false);
  return (
    <>
      <section aria-label="Schema browser" className="hidden md:block">
        <Header />
        <SqlTree navigate={(href) => router.push(href)} onInsert={onInsert} onQuery={onQuery} />
      </section>
      <div className="px-4 pt-3 md:hidden">
        <TreeSheet open={sheet} onOpenChange={setSheet} title="Catalog">
          <SqlTree
            navigate={(href) => router.push(href)}
            onInsert={(text) => {
              setSheet(false);
              onInsert(text);
            }}
            onQuery={
              onQuery
                ? (fullName) => {
                    setSheet(false);
                    onQuery(fullName);
                  }
                : undefined
            }
          />
        </TreeSheet>
      </div>
    </>
  );
}
