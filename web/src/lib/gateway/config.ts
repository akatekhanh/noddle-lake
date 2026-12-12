// Where the browser reaches the query gateway (data_paths.dashboard_query).
// The gateway_url the metastore returns with each data token wins (it is
// the workspace's own data plane, DataPlane.gateway_url); otherwise
// NEXT_PUBLIC_LAKE_GATEWAY_URL; otherwise the local dev default. Same order
// as the AI gateway (ai-gateway.ts).
export const DEFAULT_GATEWAY_URL = "http://localhost:8485";

export function gatewayBaseUrl(fromToken?: string): string {
  const configured = process.env.NEXT_PUBLIC_LAKE_GATEWAY_URL;
  const base = fromToken || configured || DEFAULT_GATEWAY_URL;
  return base.replace(/\/+$/, "");
}
