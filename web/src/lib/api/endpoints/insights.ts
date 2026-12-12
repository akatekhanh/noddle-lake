import { http, unwrap } from "../client";
import type { components, paths } from "../schema";
import { gatewayRequest } from "@/lib/gateway/request";

// Query insights and compute health (business-spec insights, CAP-INSIGHT).
// Query history and health are M1 and come from the control plane; a
// statement's text and profile are M2 and come from the data plane's query
// gateway (getStatementProfile), never through the control plane.

type Schemas = components["schemas"];

export type QueryHistoryEntry = Schemas["QueryHistoryEntry"];
export type QueryStatus = QueryHistoryEntry["status"];
export type QuerySource = NonNullable<QueryHistoryEntry["source"]>;
export type StatementProfile = Schemas["StatementProfile"];
export type ProfileOperator = NonNullable<StatementProfile["operators"]>[number];
export type ComputeHealth = Schemas["ComputeHealth"];
export type HealthSample = NonNullable<ComputeHealth["samples"]>[number];
export type HealthTransition = ComputeHealth["timeline"][number];
export type HealthAgent = NonNullable<ComputeHealth["agents"]>[number];

export type QueryHistoryFilter = NonNullable<paths["/1.0/lake/query-history"]["get"]["parameters"]["query"]>;
export type QueryHistoryPage = { entries: QueryHistoryEntry[]; next_page_token?: string | null };

/** One page of query history (M1 only, newest first). */
export async function listQueryHistory(filter: QueryHistoryFilter): Promise<QueryHistoryPage> {
  return unwrap(await http().GET("/1.0/lake/query-history", { params: { query: filter } }));
}

// getComputeHealth (tag insights) lives with the compute calls; re-exported
// here so the insights area has one import site.
export { getComputeHealth } from "./compute";

/** Statement text and operator profile, from the data plane (author or CAN_MONITOR). */
export function getStatementProfile(workspace: string, id: string): Promise<StatementProfile> {
  return gatewayRequest<StatementProfile>(workspace, `/1.0/lake/statements/${encodeURIComponent(id)}/profile`);
}
