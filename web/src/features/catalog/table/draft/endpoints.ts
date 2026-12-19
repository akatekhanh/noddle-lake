import type { ServingEndpoint } from "@/lib/api/endpoints/ai";

// Which serving endpoint drafts descriptions: one with a chat model that the
// caller can query (CAN_QUERY or CAN_MANAGE). The default is, in order, the
// caller's last pick in this workspace, the workspace's chat default for
// the AI functions (getAiFunctionSettings.chat_endpoint, phase 14), then
// the first such endpoint by name.

const KEY = (workspace: string) => `lake.catalog.draft-endpoint.${workspace}`;

function chatModel(e: ServingEndpoint): boolean {
  return e.config.served_entities.some((s) => (s.external_model?.task ?? "chat") === "chat");
}

/** Endpoints the caller can draft with, by name. */
export function draftEndpoints(endpoints: readonly ServingEndpoint[] | undefined): ServingEndpoint[] {
  return (endpoints ?? [])
    .filter((e) => (e.caller_level === "CAN_QUERY" || e.caller_level === "CAN_MANAGE") && e.state !== "STOPPED" && chatModel(e))
    .sort((a, b) => a.name.localeCompare(b.name));
}

export function rememberedEndpoint(workspace: string): string | null {
  try {
    return window.localStorage.getItem(KEY(workspace));
  } catch {
    return null;
  }
}

export function rememberEndpoint(workspace: string, name: string): void {
  try {
    window.localStorage.setItem(KEY(workspace), name);
  } catch {
    // Private mode: the pick is simply not remembered.
  }
}

/** The endpoint preselected among `usable`. */
export function defaultEndpoint(usable: readonly ServingEndpoint[], prefer: readonly (string | null | undefined)[]): string | null {
  for (const name of prefer) if (name && usable.some((e) => e.name === name)) return name;
  return usable[0]?.name ?? null;
}
