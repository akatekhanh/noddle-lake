"use client";

import { Search } from "lucide-react";
import { useMemo, useState } from "react";
import { Input } from "@/components/kit";
import type { CatalogPath } from "../paths";
import { useCatalogPages } from "../paging";
import { CatalogNode } from "./tree-branches";
import { nodeId, TreeContext, visibleUnderFilter, type TreeState } from "./tree-context";
import { TreeMore, TreeNote } from "./tree-note";
import { handleTreeKeys } from "./tree-keyboard";

type Props = {
  /** The securable shown in the detail pane; its path is expanded. */
  selected: CatalogPath;
  navigate: (href: string) => void;
};

function selectedNode({ catalog, schema, table }: CatalogPath): string | null {
  if (catalog && schema && table) return nodeId.table(catalog, schema, table);
  if (catalog && schema) return nodeId.schema(catalog, schema);
  if (catalog) return nodeId.catalog(catalog);
  return null;
}

/** Catalog > schema > table browser: lazy, keyboard navigable, filterable. */
export function CatalogTree({ selected, navigate }: Props) {
  const catalogs = useCatalogPages();
  const [filter, setFilter] = useState("");
  // Explicit user toggles win; otherwise the selected path is open.
  const [toggled, setToggled] = useState<Record<string, boolean>>({});

  const routeOpen = useMemo(() => {
    const open = new Set<string>();
    if (selected.catalog) open.add(nodeId.catalog(selected.catalog));
    if (selected.catalog && selected.schema) open.add(nodeId.schema(selected.catalog, selected.schema));
    return open;
  }, [selected.catalog, selected.schema]);

  const state: TreeState = {
    isExpanded: (id) => toggled[id] ?? routeOpen.has(id),
    setExpanded: (id, expanded) => setToggled((current) => ({ ...current, [id]: expanded })),
    filter: filter.trim().toLowerCase(),
    selectedId: selectedNode(selected),
    navigate,
  };

  const visible = catalogs.rows?.filter((c) => visibleUnderFilter(c.name, state.filter, state.isExpanded(nodeId.catalog(c.name))));

  return (
    <TreeContext.Provider value={state}>
      <div className="flex flex-col gap-2 p-3">
        <div className="relative">
          <Search aria-hidden className="pointer-events-none absolute top-2 left-2.5 size-4 text-ink/60" />
          <Input
            type="search"
            aria-label="Filter catalog tree"
            placeholder="Filter loaded names"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            className="pl-8"
          />
        </div>
        <ul role="tree" aria-label="Catalog browser" onKeyDown={handleTreeKeys} className="flex flex-col">
          {catalogs.isPending ? <TreeNote level={1} loading /> : null}
          {catalogs.isError ? <TreeNote level={1} text="Could not load catalogs" /> : null}
          {visible?.length === 0 && !catalogs.hasMore ? <TreeNote level={1} text={catalogs.rows?.length ? "No matches" : "No catalogs"} /> : null}
          {visible?.map((catalog, index) => (
            <CatalogNode key={catalog.name} catalog={catalog.name} tabStop={index === 0} />
          ))}
          {catalogs.hasMore && !catalogs.isError ? (
            <TreeMore level={1} noun="catalogs" loading={catalogs.isFetchingNextPage} onLoadMore={catalogs.loadMore} />
          ) : null}
        </ul>
      </div>
    </TreeContext.Provider>
  );
}
