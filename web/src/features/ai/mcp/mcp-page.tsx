"use client";

import { useQuery } from "@tanstack/react-query";
import { KeyRound, Plug } from "lucide-react";
import Link from "next/link";
import { useState } from "react";
import { Card, CopyButton, Field, PageBody, PageHeader, SegmentedControl, Select, type SelectOption } from "@/components/kit";
import { useWorkspaceRoute } from "@/consoles/workspace/workspace-context";
import { http, unwrap } from "@/lib/api/client";
import { useCatalogs, useSchemas } from "@/features/catalog/queries";
import { useAiGatewayUrl, useServingEndpoints } from "../queries";
import { clientConfig, SCOPES, serverName, serverPath, serverUrl, type McpScope, type ServerChoice } from "./scopes";
import { ToolsPreview } from "./tools-preview";

// /w/<workspace>/mcp: the managed MCP servers of this workspace's AI gateway
// (business-spec ai.mcp). Pick a scope, copy its URL or a client
// configuration, get a token, and see the tools you would get.

const NONE = "__none__";

function options(names: string[] | undefined, placeholder: string): SelectOption[] {
  return names && names.length > 0 ? names.map((n) => ({ value: n, label: n })) : [{ value: NONE, label: placeholder, disabled: true }];
}

/** Spaces the caller may see (first page; the metastore trims by CAN_VIEW). */
function useSpaces(enabled: boolean) {
  const { workspace } = useWorkspaceRoute();
  return useQuery({
    queryKey: ["ai", workspace.id, "mcp-spaces"],
    queryFn: async () => unwrap(await http().GET("/1.0/lake/qa-spaces", { params: { query: { max_results: 200 } } })).spaces,
    enabled,
    staleTime: 60_000,
  });
}

function UrlLine({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex min-w-0 items-center gap-2 rounded-md bg-subtle px-3 py-2">
      <span className="min-w-0 flex-1 font-mono text-xs break-all text-ink" aria-label={label}>
        {value}
      </span>
      <CopyButton value={value} label={`Copy ${label.toLowerCase()}`} size="sm" />
    </div>
  );
}

function ServerPicker({ choice, onChange }: { choice: ServerChoice; onChange: (next: ServerChoice) => void }) {
  const schemaScoped = choice.scope === "functions" || choice.scope === "vector-search";
  const catalogs = useCatalogs();
  const schemas = useSchemas(choice.catalog ?? "");
  const spaces = useSpaces(choice.scope === "qa-spaces");
  const endpoints = useServingEndpoints();
  const set = (patch: Partial<ServerChoice>) => onChange({ ...choice, ...patch });
  const endpointOptions: SelectOption[] = [{ value: NONE, label: "None - the gateway's per-caller limit only" }, ...(endpoints.data ?? []).map((e) => ({ value: e.name, label: e.name }))];
  return (
    <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
      {schemaScoped ? (
        <>
          <Field id="mcp-catalog" label="Catalog">
            <Select
              id="mcp-catalog"
              value={choice.catalog ?? ""}
              placeholder={catalogs.isPending ? "Loading..." : "Pick a catalog"}
              options={options(catalogs.data?.map((c) => c.name ?? "").filter(Boolean), "No catalog you can browse")}
              onValueChange={(catalog) => set({ catalog, schema: undefined })}
            />
          </Field>
          <Field id="mcp-schema" label="Schema">
            <Select
              id="mcp-schema"
              value={choice.schema ?? ""}
              disabled={!choice.catalog}
              placeholder={choice.catalog ? "Pick a schema" : "Pick a catalog first"}
              options={options(choice.catalog ? schemas.data?.map((s) => s.name ?? "").filter(Boolean) : [], "No schema you can browse")}
              onValueChange={(schema) => set({ schema })}
            />
          </Field>
        </>
      ) : null}
      {choice.scope === "qa-spaces" ? (
        <Field id="mcp-space" label="Q&A space">
          <Select
            id="mcp-space"
            value={choice.spaceId ?? ""}
            placeholder={spaces.isPending ? "Loading..." : "Pick a space"}
            options={
              spaces.data && spaces.data.length > 0
                ? spaces.data.map((s) => ({ value: s.id, label: s.title, hint: s.caller_level === "CAN_VIEW" ? "View only - asking needs CAN_RUN" : undefined }))
                : [{ value: NONE, label: "No Q&A space you can see", disabled: true }]
            }
            onValueChange={(spaceId) => set({ spaceId })}
          />
        </Field>
      ) : null}
      <Field id="mcp-endpoint" label="Governing endpoint" optional hint="Its rate limits, guardrails, usage, inference table and traces apply to every tool call; callers need CAN_QUERY on it.">
        <Select id="mcp-endpoint" value={choice.endpoint ?? NONE} options={endpointOptions} onValueChange={(v) => set({ endpoint: v === NONE ? undefined : v })} />
      </Field>
    </div>
  );
}

export function McpPage() {
  const { root } = useWorkspaceRoute();
  const gateway = useAiGatewayUrl();
  const [choice, setChoice] = useState<ServerChoice>({ scope: "sql" });
  const scope = SCOPES.find((s) => s.value === choice.scope)!;
  const url = serverUrl(gateway, choice);
  const path = serverPath(choice);
  const securable =
    choice.scope === "sql" ? "a SQL warehouse" : choice.scope === "qa-spaces" ? "this Q&A space" : `${choice.catalog ?? ""}.${choice.schema ?? ""}`;
  return (
    <PageBody>
      <PageHeader
        title="MCP servers"
        icon={Plug}
        description="Managed Model Context Protocol servers in the data plane of this workspace. Any MCP client can use functions, vector indexes, Q&A spaces and read-only SQL as tools - always as the person or service principal whose token it sends."
      />
      <div className="flex flex-col gap-4">
        <Card title="Server" description={`${scope.tools} Needs ${scope.needs}`}>
          <div className="flex flex-col gap-3">
            <SegmentedControl
              aria-label="Scope"
              options={SCOPES.map(({ value, label }) => ({ value, label }))}
              value={choice.scope}
              onChange={(next: McpScope) => setChoice({ scope: next, catalog: choice.catalog, schema: choice.schema, endpoint: choice.endpoint })}
            />
            <ServerPicker choice={choice} onChange={setChoice} />
            {url ? <UrlLine label="Server URL" value={url} /> : <p className="text-xs text-muted">Pick the catalog and schema of the scope, or a Q&A space, to get its URL.</p>}
          </div>
        </Card>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <Card
            title="Client configuration"
            description="Streamable HTTP with a bearer token - paste it into your MCP client's server list and put your token in place of the placeholder."
            actions={url ? <CopyButton value={clientConfig(serverName(choice), url)} label="Copy client configuration" size="sm" /> : null}
          >
            <pre aria-label="Client configuration" className="overflow-x-auto rounded-md bg-subtle p-3 font-mono text-xs leading-5 text-foreground">
              {url ? clientConfig(serverName(choice), url) : "Pick a server first."}
            </pre>
          </Card>
          <Card title="Token" icon={KeyRound} description="The server acts as whoever the token belongs to; there is no shared identity.">
            <div className="flex flex-col gap-2 text-xs text-foreground">
              <p>
                Use a personal access token -{" "}
                <Link href={`${root}/settings?tab=tokens`} className="font-medium text-accent hover:underline">
                  create one under Settings, Tokens
                </Link>
                . A service principal uses its OAuth token (client credentials). Short-lived data tokens work too.
              </p>
              <p className="text-muted">Each tool runs with exactly your grants: functions need EXECUTE, tables SELECT, warehouses CAN_USE, spaces CAN_RUN. A refusal names the privilege to ask for.</p>
            </div>
          </Card>
        </div>
        <ToolsPreview path={path} scope={choice.scope} securable={securable} />
      </div>
    </PageBody>
  );
}
