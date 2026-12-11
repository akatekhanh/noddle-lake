// Where the browser reaches the query gateway (data_paths.dashboard_query).
// NEXT_PUBLIC_LAKE_GATEWAY_URL wins; otherwise the gateway_url the
// metastore returns with each data token; otherwise the local dev default.
export const DEFAULT_GATEWAY_URL = "http://localhost:8485";

export function gatewayBaseUrl(fromToken?: string): string {
  const configured = process.env.NEXT_PUBLIC_LAKE_GATEWAY_URL;
  const base = configured || fromToken || DEFAULT_GATEWAY_URL;
  return base.replace(/\/+$/, "");
}
