"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { PanelLeft } from "lucide-react";
import { useParams, useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { Button } from "@/components/kit";
import { decodeSegment, type CatalogPath } from "../paths";
import { CatalogTree } from "../tree/catalog-tree";

/**
 * Full-bleed catalog workbench: tree pane (sticky, own scroll) and detail
 * pane (scrolls with <main>). Below md the tree opens in a drawer.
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
      <aside aria-label="Catalog browser pane" className="hidden w-72 shrink-0 border-r border-parchment bg-parchment/25 md:block">
        <div className="sticky top-0 h-dvh overflow-y-auto">
          <CatalogTree selected={selected} navigate={navigate} />
        </div>
      </aside>
      <div className="min-w-0 flex-1 px-4 py-5 sm:px-6">
        <div className="mb-3 md:hidden">
          <RadixDialog.Root open={drawer} onOpenChange={setDrawer}>
            <RadixDialog.Trigger asChild>
              <Button size="sm" icon={PanelLeft}>
                Browse catalog
              </Button>
            </RadixDialog.Trigger>
            <RadixDialog.Portal>
              <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30" />
              <RadixDialog.Content className="fixed inset-y-0 left-0 z-50 w-80 max-w-[90vw] overflow-y-auto border-r border-parchment bg-background focus:outline-none">
                <RadixDialog.Title className="px-3 pt-3 text-[13px] font-semibold text-ink">Browse catalog</RadixDialog.Title>
                <RadixDialog.Description className="sr-only">Catalogs, schemas and tables</RadixDialog.Description>
                <CatalogTree selected={selected} navigate={navigate} />
              </RadixDialog.Content>
            </RadixDialog.Portal>
          </RadixDialog.Root>
        </div>
        {children}
      </div>
    </div>
  );
}
