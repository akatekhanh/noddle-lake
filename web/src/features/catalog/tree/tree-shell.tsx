"use client";

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronsDownUp, RotateCw, Search, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { Button, Input, useToast } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { getCatalog } from "@/lib/api/endpoints/catalog";
import type { CatalogInfo } from "@/lib/api/types";
import { useOptionalSession } from "@/lib/session/session-context";
import { useCatalogPages } from "../paging";
import type { CatalogPath, ObjectKind } from "../paths";
import { catalogKeys } from "../queries";
import { useRecentNodes } from "./recent";
import type { CatalogRow } from "./tree-branches";
import { nodeId, reach, TreeContext, type Reach, type TreeMode, type TreeState } from "./tree-context";
import { handleTreeKeys } from "./tree-keyboard";
import { catalogNodeKind, type TreeNodeInfo } from "./tree-node";
import { TreeError, TreeMore, TreeNote } from "./tree-note";
import { DATABASES_FOLD, sectionOf, usePins, useSectionState, type SectionId } from "./tree-prefs";
import { useLoadedHits } from "./tree-search";
import { FilterEmpty, SectionHeading } from "./tree-sections";

// The frame both trees share (Catalog explorer and SQL schema browser): the
// filter box, the tree state, and the root level in sections - Pinned
// (local, per user), Recent, Lakehouse (managed catalogs), Databases
// (database instance catalogs, folded when there are many), Foreign and
// System - each collapsible and remembered. Each tree supplies its rows.

export type SelectedPath = CatalogPath & { kind?: ObjectKind | null };

type Props = {
  mode: TreeMode;
  /** The securable shown in the detail pane (explore); its path is expanded. */
  selected?: SelectedPath;
  navigate: (href: string) => void;
  onInsert?: (text: string) => void;
  /** The SQL editor's link for a table's sample query (explore). */
  queryHref?: (fullName: string) => string;
  renderCatalog: (row: CatalogRow, opts: { tabStop: boolean; reach: Reach }) => ReactNode;
  renderRecent: (node: TreeNodeInfo, tabStop: boolean) => ReactNode;
};

function selectedNode({ catalog, schema, table, kind }: SelectedPath): string | null {
  if (catalog && schema && table) return kind ? nodeId.object(kind, catalog, schema, table) : nodeId.table(catalog, schema, table);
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

const toRow = (c: CatalogInfo): CatalogRow => ({ name: c.name, kind: catalogNodeKind(c), browseOnly: c.browse_only, owner: c.owner, comment: c.comment });

const SECTIONS: { id: SectionId; label: string }[] = [
  { id: "lakehouse", label: "Lakehouse" },
  { id: "databases", label: "Databases" },
  { id: "foreign", label: "Foreign" },
  { id: "system", label: "System" },
];

type Toggles = Record<string, boolean>;

export function TreeShell({ mode, selected = {}, navigate, onInsert, queryHref, renderCatalog, renderRecent }: Props) {
  const { workspace } = useWorkspaceRoute();
  const session = useOptionalSession();
  const { toast } = useToast();
  const client = useQueryClient();
  const catalogs = useCatalogPages();
  const recent = useRecentNodes(`${workspace.id}.${mode}`);
  const pins = usePins(`${session?.principal ?? "me"}.${workspace.id}`);
  const sections = useSectionState(mode);
  const [filterText, setFilterText] = useState("");
  const [toggled, setToggled] = useState<Toggles>({});
  const [filterToggled, setFilterToggled] = useState<{ filter: string; ids: Toggles }>({ filter: "", ids: {} });
  const [active, setActive] = useState<string | null>(null);

  const filter = filterText.trim().toLowerCase();
  const filtering = filter !== "";
  const path = filter.includes(".") ? filter.split(".").map((part) => part.trim()) : null;
  const hits = useLoadedHits(filter);

  // Open by default: typed folders and the route's path (explore). While
  // filtering, also the dotted path and the way down to loaded matches -
  // over the user's own toggles, which a filter keeps apart (cleared when
  // the filter changes).
  const open = new Set<string>();
  if (mode === "explore" && selected.catalog) open.add(nodeId.catalog(selected.catalog));
  if (mode === "explore" && selected.catalog && selected.schema) open.add(nodeId.schema(selected.catalog, selected.schema));
  const auto = new Set<string>();
  if (path && path.length > 1) auto.add(nodeId.catalog(path[0]!));
  if (path && path.length > 2) auto.add(nodeId.schema(path[0]!, path[1]!));
  for (const c of hits.catalogs) auto.add(nodeId.catalog(c));
  for (const s of hits.schemas) auto.add(`s:${s}`);
  const filterToggles = filterToggled.filter === filter ? filterToggled.ids : {};

  const state: TreeState = {
    mode,
    isExpanded: (id) => filterToggles[id] ?? (auto.has(id) || auto.has(id.toLowerCase()) || (toggled[id] ?? (id.startsWith("f:") || open.has(id)))),
    setExpanded: (id, expanded) => {
      if (filtering) setFilterToggled({ filter, ids: { ...filterToggles, [id]: expanded } });
      else setToggled((current) => ({ ...current, [id]: expanded }));
    },
    filter,
    path,
    hits,
    selectedId: mode === "explore" ? selectedNode(selected) : active,
    navigate,
    insert: onInsert,
    activate: (node) => setActive(node.id),
    // Recent rows carry a "recent:" id prefix so they never clash with the tree's own.
    remember: (node) => recent.remember({ id: node.id.replace(/^recent:/, ""), kind: node.kind, name: node.name, fullName: node.fullName, href: node.href }),
    copy: (text) => {
      navigator.clipboard.writeText(text).then(
        () => toast({ title: `Copied ${text}.` }),
        () => toast({ title: "Could not copy", description: "The browser refused clipboard access.", tone: "error" }),
      );
    },
    isPinned: pins.isPinned,
    togglePin: (node) => pins.toggle({ name: node.name, kind: node.kind }),
    queryHref,
  };

  const rows = catalogs.rows ?? [];
  const loaded = (name: string) => rows.some((c) => c.name.toLowerCase() === name.toLowerCase());
  const reachOf = (name: string) => reach(state, 1, name, false, hits.catalogs.has(name));

  // A catalog that is not loaded yet, looked up by its exact name.
  const settled = useSettled(filter);
  const wanted = (path ? path[0] : settled) ?? "";
  const filterLookup = settled !== "" && wanted.length >= 2 && catalogs.hasMore && !loaded(wanted) ? wanted : "";
  // The explorer's selected catalog may sit on a page not loaded yet: show it anyway.
  const routeLookup = mode === "explore" && !filtering && selected.catalog && catalogs.rows && !loaded(selected.catalog) ? selected.catalog : "";
  const lookupName = filterLookup || routeLookup;
  const lookup = useQuery({ queryKey: catalogKeys.detail(lookupName), queryFn: () => getCatalog(lookupName), enabled: lookupName !== "", retry: false });
  const found = lookupName !== "" && lookup.data ? lookup.data : null;

  // Pinned catalogs leave their section; one not loaded yet still shows from its stored kind.
  const pinned: CatalogRow[] = pins.pins
    .map((pin) => {
      const info = rows.find((c) => c.name === pin.name);
      return info ? toRow(info) : { name: pin.name, kind: pin.kind };
    })
    .filter((row) => reachOf(row.name).visible);
  const grouped: Record<SectionId, CatalogRow[]> = { pinned: [], recent: [], lakehouse: [], databases: [], foreign: [], system: [] };
  for (const c of rows) if (!pins.isPinned(c.name) && reachOf(c.name).visible) grouped[sectionOf(c)].push(toRow(c));

  const collapsed = (id: SectionId, fallback = false) => !filtering && sections.isCollapsed(id, fallback);
  const showRecent = !filtering && recent.recent.length > 0;
  const pinnedOpen = !collapsed("pinned");
  const recentOpen = !collapsed("recent");
  const folded = (id: SectionId) => collapsed(id, id === "databases" && grouped[id].length > DATABASES_FOLD);

  // The first row shown takes the tab stop when nothing is selected.
  const firstShown =
    (pinnedOpen ? pinned[0]?.name : undefined) ??
    (showRecent && recentOpen ? `recent:${recent.recent[0]?.id}` : undefined) ??
    found?.name ??
    SECTIONS.map((s) => (folded(s.id) ? undefined : grouped[s.id][0]?.name)).find(Boolean);
  const catalogRows = (list: CatalogRow[]) => list.map((row) => renderCatalog(row, { tabStop: row.name === firstShown, reach: reachOf(row.name) }));
  const shown = pinned.length + SECTIONS.reduce((n, s) => n + grouped[s.id].length, 0);

  const collapseAll = () => {
    const ids = [...Object.keys(toggled), ...open, ...auto, ...Object.keys(filterToggles)];
    const closed = Object.fromEntries(ids.map((id) => [id, false]));
    setToggled(closed);
    if (filtering) setFilterToggled({ filter, ids: closed });
  };
  const refresh = () => void client.invalidateQueries({ queryKey: catalogKeys.all });

  return (
    <TreeContext.Provider value={state}>
      <div className="flex flex-col gap-2 p-2.5">
        <div className="flex items-center gap-1">
          <div className="relative min-w-0 flex-1">
            <Search aria-hidden className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-muted" />
            <Input
              type="search"
              compact
              aria-label="Filter catalog tree"
              placeholder="Search objects"
              title="Search loaded catalogs, schemas and tables; type catalog.schema.table to open a path"
              value={filterText}
              onChange={(event) => setFilterText(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape") setFilterText("");
              }}
              className="pr-7 pl-8 [&::-webkit-search-cancel-button]:hidden"
            />
            {filterText ? (
              <button type="button" aria-label="Clear filter" onClick={() => setFilterText("")} className="absolute top-1/2 right-1.5 -translate-y-1/2 rounded p-0.5 text-muted hover:text-ink">
                <X aria-hidden className="size-3.5" />
              </button>
            ) : null}
          </div>
          <Button size="xs" variant="ghost" iconOnly icon={ChevronsDownUp} aria-label="Collapse all" onClick={collapseAll} />
          <Button size="xs" variant="ghost" iconOnly icon={RotateCw} aria-label="Refresh catalog tree" onClick={refresh} />
        </div>
        <ul role="tree" aria-label="Catalog browser" onKeyDown={handleTreeKeys} className="flex flex-col">
          {pinned.length > 0 ? (
            <>
              <SectionHeading label="Pinned" count={pinned.length} collapsed={!pinnedOpen} onToggle={() => sections.setCollapsed("pinned", pinnedOpen)} />
              {pinnedOpen ? catalogRows(pinned) : null}
            </>
          ) : null}
          {showRecent ? (
            <>
              <SectionHeading label="Recent" collapsed={!recentOpen} onToggle={() => sections.setCollapsed("recent", recentOpen)} action={{ label: "Clear", onClick: recent.clear }} />
              {recentOpen ? recent.recent.map((node) => renderRecent({ ...node, id: `recent:${node.id}` }, `recent:${node.id}` === firstShown)) : null}
            </>
          ) : null}
          {found ? (
            <>
              <SectionHeading label={filterLookup ? "Found on the server" : "Open"} />
              {renderCatalog(toRow(found), { tabStop: found.name === firstShown, reach: { visible: true, under: false } })}
            </>
          ) : null}
          {catalogs.isPending ? <TreeNote level={1} loading /> : null}
          {catalogs.isError && !catalogs.rows ? <TreeError level={1} text="Could not load catalogs" onRetry={() => void catalogs.refetch()} /> : null}
          {SECTIONS.map(({ id, label }) =>
            grouped[id].length === 0 ? null : (
              <SectionRows key={id} label={label} count={grouped[id].length} collapsed={folded(id)} onToggle={() => sections.setCollapsed(id, !folded(id))}>
                {folded(id) ? null : catalogRows(grouped[id])}
              </SectionRows>
            ),
          )}
          {catalogs.rows && rows.length === 0 && catalogs.hasMore && !found ? (
            <TreeNote level={1} text="None of the catalogs read so far are yours to browse. Load more, or type a catalog name." />
          ) : null}
          {catalogs.rows && rows.length === 0 && !catalogs.hasMore && !found ? <TreeNote level={1} text="No catalogs you can browse" /> : null}
          {rows.length > 0 && filtering && shown === 0 && !found && !catalogs.hasMore ? <FilterEmpty filter={filterText.trim()} onClear={() => setFilterText("")} /> : null}
          {filterLookup !== "" && lookup.isError && shown === 0 ? <TreeNote level={1} text={`No loaded catalog matches; none is named "${lookupName}".`} /> : null}
          {catalogs.hasMore ? <TreeMore level={1} noun="catalogs" loading={catalogs.isFetchingNextPage} onLoadMore={catalogs.loadMore} /> : null}
          {catalogs.isFetchNextPageError ? <TreeError level={1} text="Could not load more" onRetry={catalogs.loadMore} /> : null}
        </ul>
      </div>
    </TreeContext.Provider>
  );
}

function SectionRows({ label, count, collapsed, onToggle, children }: { label: string; count: number; collapsed: boolean; onToggle: () => void; children: ReactNode }) {
  return (
    <>
      <SectionHeading label={label} count={count} collapsed={collapsed} onToggle={onToggle} />
      {children}
    </>
  );
}
