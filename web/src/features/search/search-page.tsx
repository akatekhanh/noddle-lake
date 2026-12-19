"use client";

import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Search } from "lucide-react";
import { useRouter } from "next/navigation";
import { useEffect, useState } from "react";
import { Card, DataTable, EmptyState, FilterChips, PageBody, PageHeader, Toolbar, type Column, type FilterOption } from "@/components/kit";
import { BrowseOnlyMark, CopyButton, NameCell, PrincipalChip, RelativeTime } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { useUrlState } from "@/lib/url-state";
import { SEARCH_TYPES, searchObjects, type SearchResult, type SearchType } from "./api";
import { matchNote, resultHref, resultIcon, TYPE_LABEL, TYPE_PLURAL } from "./results";

const PAGE_RESULTS = 50;

/** `value` once it has not changed for `delayMs`. */
function useSettled<T>(value: T, delayMs = 250): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), delayMs);
    return () => window.clearTimeout(timer);
  }, [value, delayMs]);
  return settled;
}

/** `?type=table,view` -> the known types, in canonical order. */
export function parseTypes(raw: string | null): SearchType[] {
  const wanted = new Set((raw ?? "").split(",").map((t) => t.trim()));
  return SEARCH_TYPES.filter((t) => wanted.has(t));
}

export const searchKeys = {
  results: (q: string, types: readonly SearchType[]) => ["search", q, types.join(",")] as const,
};

function columns(root: string): Column<SearchResult>[] {
  return [
    {
      id: "name",
      header: "Name",
      flex: true,
      cell: (r) => {
        const note = matchNote(r);
        return (
          <NameCell
            icon={resultIcon(r, { tile: true, size: "md" })}
            name={
              <span className="inline-flex items-center gap-1.5 break-all">
                {r.full_name}
                {r.browse_only ? <BrowseOnlyMark /> : null}
              </span>
            }
            href={resultHref(root, r)}
            secondary={
              r.comment || note ? (
                <>
                  {note ? <span className="text-foreground">{note}</span> : null}
                  {r.comment ? <span className="break-words">{r.comment}</span> : null}
                </>
              ) : undefined
            }
          />
        );
      },
    },
    { id: "type", header: "Type", cell: (r) => <span className="text-xs text-foreground">{TYPE_LABEL[r.type]}</span> },
    { id: "owner", header: "Owner", cell: (r) => (r.owner ? <PrincipalChip name={r.owner} /> : null), hideBelow: "md" },
    { id: "updated", header: "Updated", cell: (r) => (r.updated_at ? <RelativeTime ms={r.updated_at} /> : null), hideBelow: "lg" },
  ];
}

/**
 * /w/<workspace>/search?q=&type=: every object the caller may browse whose
 * name, comment or column names match, ranked by the server (exact, prefix,
 * word, name, column, comment), with type facets counting the visible
 * matches. The command palette's "See all results" lands here.
 */
export function SearchPage() {
  const { root } = useWorkspaceRoute();
  const router = useRouter();
  const { get, patch } = useUrlState();
  const typed = get("q") ?? "";
  const [draft, setDraft] = useState(typed);
  const q = useSettled(draft.trim());
  const types = parseTypes(get("type"));
  useEffect(() => {
    if (q !== (get("q") ?? "")) patch({ q: q || null });
  }, [q, get, patch]);

  const results = useQuery({
    queryKey: searchKeys.results(q, types),
    queryFn: ({ signal }) => searchObjects({ q, types, maxResults: PAGE_RESULTS }, signal),
    enabled: q.length > 0,
    placeholderData: keepPreviousData,
  });
  const data = q ? results.data : undefined;
  const counts = new Map(data?.facets.map((f) => [f.type, f.count]) ?? []);
  const options: FilterOption[] = SEARCH_TYPES.filter((t) => types.includes(t) || (counts.get(t) ?? 0) > 0).map((t) => ({
    value: t,
    label: TYPE_PLURAL[t],
    count: counts.get(t) ?? 0,
  }));
  const total = data?.facets.reduce((sum, f) => sum + f.count, 0) ?? 0;

  return (
    <PageBody>
      <PageHeader
        title="Search"
        icon={Search}
        description="Catalogs, schemas, tables, views, volumes, functions, models, serving endpoints and vector indexes you can browse, by name, comment or column name. A word with a dot matches full names, such as sales.orders."
      />
      <Toolbar
        search={{ value: draft, onChange: setDraft, placeholder: "Search objects", label: "Search objects" }}
        filters={
          options.length > 0 ? (
            <FilterChips aria-label="Object types" options={options} value={types} onChange={(next) => patch({ type: next.length ? next.join(",") : null })} />
          ) : null
        }
        summary={data ? `${data.results.length} of ${total}` : undefined}
      />
      {data?.truncated ? (
        <p role="note" className="mb-2 text-xs text-muted">
          More objects match than one search examines; add words to narrow it down.
        </p>
      ) : null}
      {q ? (
        <Card flush>
          <DataTable
            aria-label="Search results"
            columns={columns(root)}
            rows={data?.results}
            rowKey={(r) => `${r.type}:${r.full_name}`}
            error={results.error}
            onRetry={() => void results.refetch()}
            paged={false}
            fetching={results.isFetching && !results.isPending}
            onRowClick={(r) => router.push(resultHref(root, r))}
            rowActions={(r) => <CopyButton value={r.full_name} label={`Copy ${r.full_name}`} />}
            empty={
              <EmptyState
                kind="no-matches"
                compact
                description={types.length ? "Nothing you can browse matches in these types." : "Nothing you can browse matches. Objects you have no access to are never listed."}
                onClearFilters={types.length ? () => patch({ type: null }) : undefined}
              />
            }
          />
        </Card>
      ) : (
        <EmptyState
          kind="no-data"
          icon={Search}
          title="Search the catalog"
          description="Type a name, part of a comment or a column name. Press Cmd+K (Ctrl+K) anywhere in the workspace to search from the command palette."
        />
      )}
    </PageBody>
  );
}
