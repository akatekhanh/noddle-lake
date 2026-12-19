"use client";

import { useQuery } from "@tanstack/react-query";
import { RefreshCw } from "lucide-react";
import { Button, Card, Chip, DataTable, EmptyState, ErrorBanner, type Column } from "@/components/kit";
import { LockedState } from "@/components/patterns";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { listMcpTools, McpRpcError, type McpTool } from "./mcp-client";
import { SCOPES, type McpScope } from "./scopes";

// The live tools preview: tools/list of the chosen server as the signed-in
// user, so it shows exactly the tools an MCP client with their token gets.

function parameters(tool: McpTool): { name: string; type: string; required: boolean }[] {
  const props = tool.inputSchema?.properties ?? {};
  const required = new Set(tool.inputSchema?.required ?? []);
  return Object.entries(props).map(([name, p]) => ({ name, type: p.type ?? "any", required: required.has(name) }));
}

const COLUMNS: Column<McpTool>[] = [
  {
    id: "name",
    header: "Tool",
    cell: (tool) => (
      <span className="flex min-w-0 flex-col">
        <span className="font-mono text-xs break-all text-ink">{tool.name}</span>
        {tool.title && tool.title !== tool.name ? <span className="text-xs break-all text-muted">{tool.title}</span> : null}
      </span>
    ),
    sortValue: (tool) => tool.name,
  },
  { id: "description", header: "Description", flex: true, cell: (tool) => <span className="text-xs text-foreground">{tool.description ?? "-"}</span> },
  {
    id: "parameters",
    header: "Parameters",
    cell: (tool) => {
      const params = parameters(tool);
      return params.length === 0 ? (
        <span className="text-xs text-muted">None</span>
      ) : (
        <span className="flex flex-wrap gap-1">
          {params.map((p) => (
            <Chip key={p.name} tone={p.required ? "soft" : "outline"} mono>
              {`${p.name}: ${p.type}${p.required ? "" : "?"}`}
            </Chip>
          ))}
        </span>
      );
    },
    hideBelow: "md",
  },
];

/** What the caller lacks, as an access cue; null for any other failure. */
function refusal(error: unknown, scope: McpScope, securable: string) {
  if (!(error instanceof McpRpcError) || error.errorCode !== "PERMISSION_DENIED") return null;
  const privilege = error.privilege ?? SCOPES.find((s) => s.value === scope)?.needs ?? "access";
  return <LockedState compact privilege={privilege} securable={securable} ask="Ask its owner or a workspace admin for it." />;
}

type Props = { path: string | null; scope: McpScope; securable: string };

export function ToolsPreview({ path, scope, securable }: Props) {
  const { workspace } = useWorkspaceRoute();
  const tools = useQuery({
    queryKey: ["ai", workspace.id, "mcp-tools", path],
    queryFn: () => listMcpTools(workspace.name, path ?? ""),
    enabled: path !== null,
    retry: false,
    staleTime: 30_000,
  });
  const needs = SCOPES.find((s) => s.value === scope)?.needs;
  const locked = tools.error ? refusal(tools.error, scope, securable) : null;
  return (
    <Card
      title="Tools you get"
      description="tools/list of this server as you: a client using your token sees exactly these. Others see only the tools they may run."
      actions={
        <Button size="sm" variant="secondary" icon={RefreshCw} disabled={path === null || tools.isFetching} onClick={() => void tools.refetch()}>
          Refresh
        </Button>
      }
      flush
    >
      {path === null ? (
        <EmptyState kind="no-data" compact title="Pick a server" description="Choose the scope's catalog and schema, or a Q&A space, to see its tools." />
      ) : locked ? (
        locked
      ) : tools.error && !(tools.error instanceof McpRpcError) ? (
        <div className="p-3">
          <ErrorBanner error={tools.error} onRetry={() => void tools.refetch()} />
        </div>
      ) : (
        <DataTable
          aria-label="Tools of this MCP server"
          columns={COLUMNS}
          rows={tools.error ? [] : tools.data}
          rowKey={(tool) => tool.name}
          paged={false}
          fetching={tools.isFetching && !tools.isPending}
          empty={
            <EmptyState
              kind="no-data"
              compact
              title={tools.error ? "The server refused the listing" : "No tools you can run here"}
              description={tools.error instanceof McpRpcError ? tools.error.message : `Tools appear once you hold what they need: ${needs}`}
            />
          }
        />
      )}
    </Card>
  );
}
