import { gatewayRequest } from "@/lib/gateway/request";
import type { components, paths } from "../schema";
import { listComputes, type Compute } from "./compute";

// SQL warehouses (business-spec warehouse_queries, CAP-WAREHOUSE). A
// warehouse is a compute of kind sql_warehouse (listComputes, control
// plane). Statements, their results and profiles are M2: the browser calls
// the query gateway of the workspace's data plane straight, with a data
// token (architecture.yaml web_app.zones data_plane); nothing here goes
// through the metastore proxy (openapi x-served-by query_gateway; the
// shared caller is src/lib/gateway/request.ts).

type Schemas = components["schemas"];

export type Statement = Schemas["Statement"];
export type StatementStatus = Statement["status"];
export type StatementColumn = NonNullable<Statement["columns"]>[number];
export type ExecuteStatement = paths["/1.0/lake/statements"]["post"]["requestBody"]["content"]["application/json"];

/** Terminal statement states: polling stops there. */
export function isFinished(status: StatementStatus): boolean {
  return status === "succeeded" || status === "failed" || status === "cancelled";
}

/** SQL warehouses the caller holds CAN_USE on (workspace admins: all). */
export function listWarehouses(): Promise<Compute[]> {
  return listComputes({ kind: "sql_warehouse" });
}

/** Runs one read-only statement; returns it finished, or running after wait_seconds. */
export function executeStatement(workspace: string, body: ExecuteStatement): Promise<Statement> {
  return gatewayRequest<Statement>(workspace, "/1.0/lake/statements", { method: "POST", body });
}

/** The statement's state and, once succeeded, its result. */
export function getStatement(workspace: string, id: string): Promise<Statement> {
  return gatewayRequest<Statement>(workspace, `/1.0/lake/statements/${encodeURIComponent(id)}`);
}

/** Cancels a running statement; returns it cancelled or already finished. */
export function cancelStatement(workspace: string, id: string): Promise<Statement> {
  return gatewayRequest<Statement>(workspace, `/1.0/lake/statements/${encodeURIComponent(id)}/cancel`, { method: "POST" });
}
