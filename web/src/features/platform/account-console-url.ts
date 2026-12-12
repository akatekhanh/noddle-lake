// The account console's address as the platform console can name it
// (architecture.yaml#web_app.hosts): <account>.admin.<domain> next to the
// platform's own platform.<domain> host. Derived from the account name and the
// browser's location only - the platform console never calls the account's
// control plane. A byoc account's console is served by its own deployment, on
// a domain the platform does not know.
import type { Account } from "@/lib/api/types";

type Where = { protocol: string; hostname: string; port: string };

export type AccountConsoleUrl =
  | { kind: "host"; url: string }
  /** No per-console hosts (LAKE_WEB_DOMAIN unset): /account on this host, the account chosen at sign-in. */
  | { kind: "path"; url: string }
  | { kind: "byoc" };

export function accountConsoleUrl(account: Pick<Account, "name" | "deployment_mode">, where: Where): AccountConsoleUrl {
  if (account.deployment_mode === "byoc") return { kind: "byoc" };
  const port = where.port ? `:${where.port}` : "";
  const hostname = where.hostname.toLowerCase();
  if (hostname.startsWith("platform.")) {
    const domain = hostname.slice("platform.".length);
    return { kind: "host", url: `${where.protocol}//${account.name}.admin.${domain}${port}` };
  }
  return { kind: "path", url: `${where.protocol}//${hostname}${port}/account` };
}

/** The browser's location, or a neutral one during server rendering and tests without a window. */
export function currentWhere(): Where {
  if (typeof window === "undefined") return { protocol: "http:", hostname: "localhost", port: "" };
  const { protocol, hostname, port } = window.location;
  return { protocol, hostname, port };
}
