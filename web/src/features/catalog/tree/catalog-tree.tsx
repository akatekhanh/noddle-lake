"use client";

import { useQuery } from "@tanstack/react-query";
import { Search, X } from "lucide-react";
import { useEffect, useState } from "react";
import { Input, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { getCatalog } from "@/lib/api/endpoints/catalog";
import { useCatalogPages } from "../paging";
import type { CatalogPath } from "../paths";
import { catalogKeys } from "../queries";
import { useRecentNodes } from "./recent";
import { CatalogNode } from "./tree-branches";
import { nodeId, TreeContext, visibleUnder, type TreeMode, type TreeState } from "./tree-context";
import { TreeItem } from "./tree-item";
import { handleTreeKeys } from "./tree-keyboard";
import { catalogKind, type TreeNodeInfo } from "./tree-node";
import { TreeError, TreeMore, TreeNote } from "./tree-note";

type Props = {
  /** explore (Catalog explorer, the default) or sql (SQL editor side panel). */
  mode?: TreeMode;
  /** The securable shown in the detail pane (explore); its path is expanded. */
  selected?: CatalogPath;
  navigate: (href: string) => void;
  /** Inserts a name at the editor's cursor (sql mode). */
  onInsert?: (text: string) => void;
};

function selectedNode({ catalog, schema, table }: CatalogPath): string | null {
  if (catalog && schema && table) return nodeId.table(catalog, schema, table);
  if (catalog && schema) return nodeId.schema(catalog, schema);
  if (catalog) return nodeId.catalog(catalog);
  return null;
}

/** The filter, settled for 300 ms (for the server lookup). */
function useSettled(value: string): string {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), 300);
    return () => window.clearTimeout(timer);
  }, [value]);
  return settled;
}

function Heading({ children, action }: { children: string; action?: { label: string; onClick: () => void } }) {
  return (
    <li role="none" className="mt-2 flex h-6 items-center justify-between px-2 text-[10px] font-semibold tracking-wider text-muted uppercase first:mt-0">
      {children}
      {action ? (
        <button type="button" onClick={action.onClick} className="rounded px-1 font-medium tracking-normal normal-case hover:text-ink">
          {action.label}
        </button>
      ) : null}
    </li>
  );
}

/**
 * Catalog > schema > table / view / volume / function / model (> column in
 * sql mode) browser shared by the Catalog explorer and the SQL editor: lazy
 * and server-paged per level, keyboard navigable, filterable (loaded names;
 * a dotted "catalog.schema.table" filter opens that path, and a catalog
 * name not loaded yet is looked up on the server), with recent nodes on top
 * and the system catalog last.
 */
export function CatalogTree({ mode = "explore", selected = {}, navigate, onInsert }: Props) {
  const { workspace } = useWorkspaceRoute();
  const { toast } = useToast();
  const catalogs = useCatalogPages();
  const recent = useRecentNodes(`${workspace.id}.${mode}`);
  const [filterText, setFilterText] = useState("");
  const [toggled, setToggled] = useState<Record<string, boolean>>({});
  const [active, setActive] = useState<string | null>(null);

  const filter = filterText.trim().toLowerCase();
  const path = filter.includes(".") ? filter.split(".").map((part) => part.trim()) : null;

  // Open by default: the route's path (explore) and a dotted filter's path.
  const open = new Set<string>();
  if (selected.catalog) open.add(nodeId.catalog(selected.catalog));
  if (selected.catalog && selected.schema) open.add(nodeId.schema(selected.catalog, selected.schema));
  const pathOpen = new Set<string>();
  if (path && path.length > 1) pathOpen.add(nodeId.catalog(path[0]!));
  if (path && path.length > 2) pathOpen.add(nodeId.schema(path[0]!, path[1]!));

  const state: TreeState = {
    mode,
    isExpanded: (id) => toggled[id] ?? (open.has(id) || pathOpen.has(id.toLowerCase())),
    setExpanded: (id, expanded) => setToggled((current) => ({ ...current, [id]: expanded })),
    filter,
    path,
    selectedId: mode === "explore" ? selectedNode(selected) : active,
    navigate,
    insert: onInsert,
    activate: (node: TreeNodeInfo) => setActive(node.id),
    // Recent rows carry a "recent:" id prefix so they never clash with the tree's own.
    remember: (node: TreeNodeInfo) => recent.remember({ ...node, id: node.id.replace(/^recent:/, "") }),
    copy: (text: string) => {
      navigator.clipboard.writeText(text).then(
        () => toast({ title: `Copied ${text}.` }),
        () => toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" }),
      );
    },
  };

  // Managed (and foreign) catalogs first, the system catalog last.
  const rows = catalogs.rows ?? [];
  const ordered = [...rows.filter((c) => c.catalog_type !== "SYSTEM_CATALOG"), ...rows.filter((c) => c.catalog_type === "SYSTEM_CATALOG")];
  const visible = ordered.filter((c) => visibleUnder(state, 1, c.name, state.isExpanded(nodeId.catalog(c.name))));

  // A catalog that is not loaded yet, looked up by its exact name.
  const settled = useSettled(filter);
  const wanted = (path ? path[0] : settled) ?? "";
  const loaded = (name: string) => rows.some((c) => c.name.toLowerCase() === name.toLowerCase());
  const filterLookup = settled !== "" && wanted.length >= 2 && catalogs.hasMore && !loaded(wanted) ? wanted : "";
  // The explorer's selected catalog may sit on a page not loaded yet: show it anyway.
  const routeLookup = filter === "" && selected.catalog && catalogs.rows && !loaded(selected.catalog) ? selected.catalog : "";
  const lookupName = filterLookup || routeLookup;
  const lookup = useQuery({
    queryKey: catalogKeys.detail(lookupName),
    queryFn: () => getCatalog(lookupName),
    enabled: lookupName !== "",
    retry: false,
  });
  const found = lookupName !== "" && lookup.data ? lookup.data : null;

  const showRecent = filter === "" && recent.recent.length > 0;
  return (
    <TreeContext.Provider value={state}>
      <div className="flex flex-col gap-2 p-3">
        <div className="relative">
          <Search aria-hidden className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted" />
          <Input
            type="search"
            aria-label="Filter catalog tree"
            placeholder="Filter, or catalog.schema.table"
            value={filterText}
            onChange={(event) => setFilterText(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Escape") setFilterText("");
            }}
            className="pr-7 pl-8"
          />
          {filterText ? (
            <button type="button" aria-label="Clear filter" onClick={() => setFilterText("")} className="absolute top-1.5 right-1.5 rounded p-0.5 text-muted hover:text-ink">
              <X aria-hidden className="size-4" />
            </button>
          ) : null}
        </div>
        <ul role="tree" aria-label="Catalog browser" onKeyDown={handleTreeKeys} className="flex flex-col">
          {showRecent ? (
            <>
              <Heading action={{ label: "Clear", onClick: recent.clear }}>Recent</Heading>
              {recent.recent.map((node) => (
                <TreeItem key={`recent-${node.id}`} node={{ ...node, id: `recent:${node.id}` }} level={1} expandable={false} />
              ))}
            </>
          ) : null}
          {found ? (
            <>
              <Heading>{filterLookup ? "Found on the server" : "Open"}</Heading>
              <CatalogNode name={found.name} kind={catalogKind(found.catalog_type)} tabStop={!showRecent} />
            </>
          ) : null}
          {showRecent || found ? <Heading>Catalogs</Heading> : null}
          {catalogs.isPending ? <TreeNote level={1} loading /> : null}
          {catalogs.isError && !catalogs.rows ? <TreeError level={1} text="Could not load catalogs" onRetry={() => void catalogs.refetch()} /> : null}
          {visible.map((catalog, index) => (
            <CatalogNode key={catalog.name} name={catalog.name} kind={catalogKind(catalog.catalog_type)} tabStop={index === 0 && !showRecent && !found} />
          ))}
          {catalogs.rows && rows.length === 0 && catalogs.hasMore && !found ? (
            <TreeNote level={1} text="None of the catalogs read so far are yours to browse. Load more, or type a catalog name." />
          ) : null}
          {catalogs.rows && visible.length === 0 && !found && !catalogs.hasMore ? <TreeNote level={1} text={rows.length ? "No matches" : "No catalogs you can browse"} /> : null}
          {filterLookup !== "" && lookup.isError && visible.length === 0 ? <TreeNote level={1} text={`No loaded catalog matches; none is named "${lookupName}".`} /> : null}
          {catalogs.hasMore ? <TreeMore level={1} noun="catalogs" loading={catalogs.isFetchingNextPage} onLoadMore={catalogs.loadMore} /> : null}
          {catalogs.isFetchNextPageError ? <TreeError level={1} text="Could not load more" onRetry={catalogs.loadMore} /> : null}
        </ul>
      </div>
    </TreeContext.Provider>
  );
}
