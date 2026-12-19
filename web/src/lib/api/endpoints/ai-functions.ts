import { http, unwrap } from "../client";
import type { components, paths } from "../schema";

// Phase 14 (business-spec ai.ai_functions): the serving endpoints the SQL
// task functions call in a workspace. Endpoint names only (M1); prompts and
// answers never pass through the control plane.

export type AiFunctionSettings = components["schemas"]["AiFunctionSettings"];
export type UpdateAiFunctionSettings = paths["/1.0/lake/workspaces/{id}/ai-functions"]["put"]["requestBody"]["content"]["application/json"];

/** Any member of the workspace may read the defaults. */
export async function getAiFunctionSettings(workspaceId: string): Promise<AiFunctionSettings> {
  return unwrap(await http().GET("/1.0/lake/workspaces/{id}/ai-functions", { params: { path: { id: workspaceId } } }));
}

/** Replaces the defaults (WORKSPACE_ADMIN); every endpoint named must be a serving endpoint of the workspace. */
export async function updateAiFunctionSettings(workspaceId: string, body: UpdateAiFunctionSettings): Promise<AiFunctionSettings> {
  return unwrap(await http().PUT("/1.0/lake/workspaces/{id}/ai-functions", { params: { path: { id: workspaceId } }, body }));
}
