// One host per console (architecture.yaml#web_app.hosts): platform.<domain>,
// <account>.admin.<domain> and <deployment_name>.<domain>, where <domain>
// is LAKE_WEB_DOMAIN. Pure functions: the proxy, the sign-in routes and the
// sign-in pages all read the request's Host through parseConsoleHost.
import { isValidAccountName } from "@/lib/session/dev-token";

/** First labels the console hosts use themselves; never a deployment_name. */
export const RESERVED_LABELS: readonly string[] = ["platform", "admin", "www", "api", "auth", "static", "docs"];

export type ConsoleHost =
  /** LAKE_WEB_DOMAIN unset: every console under its path root on one host. */
  | { kind: "single" }
  /** The bare domain, or a host outside it (127.0.0.1): holds no session. */
  | { kind: "bare" }
  | { kind: "platform" }
  | { kind: "account"; account: string }
  | { kind: "workspace"; deployment: string }
  /** Under the domain but no console's: a reserved or malformed first label. */
  | { kind: "unknown" };

export type ConsoleTarget = { kind: "platform" } | { kind: "account"; account: string } | { kind: "workspace"; deployment: string };

/** createWorkspace deployment_name: a DNS label of 3 to 40, not reserved. */
const DEPLOYMENT_LABEL = /^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$/;

export function isDeploymentName(label: string): boolean {
  return DEPLOYMENT_LABEL.test(label) && !RESERVED_LABELS.includes(label);
}

/** LAKE_WEB_DOMAIN, lowercase, without dots at the ends; null when unset or empty. */
export function webDomain(value: string | undefined = process.env.LAKE_WEB_DOMAIN): string | null {
  const domain = (value ?? "").trim().toLowerCase().replace(/^\.+|\.+$/g, "");
  return domain === "" ? null : domain;
}

/** `Host` header split into a lowercase host name and the port suffix (`:3470` or ""). */
export function splitHost(host: string | null | undefined): { hostname: string; port: string } {
  const value = (host ?? "").trim().toLowerCase();
  if (value.startsWith("[")) {
    const end = value.indexOf("]");
    return end < 0 ? { hostname: value, port: "" } : { hostname: value.slice(0, end + 1), port: value.slice(end + 1) };
  }
  const colon = value.lastIndexOf(":");
  return colon < 0 ? { hostname: value, port: "" } : { hostname: value.slice(0, colon), port: value.slice(colon) };
}

/** Which console the request's Host names (case and port ignored). */
export function parseConsoleHost(host: string | null | undefined, domain: string | null): ConsoleHost {
  if (!domain) return { kind: "single" };
  const { hostname } = splitHost(host);
  if (hostname === domain) return { kind: "bare" };
  const suffix = `.${domain}`;
  if (!hostname.endsWith(suffix)) return { kind: "bare" };
  const head = hostname.slice(0, -suffix.length);
  if (head === "platform") return { kind: "platform" };
  if (head.endsWith(".admin")) {
    const account = head.slice(0, -".admin".length);
    return !account.includes(".") && isValidAccountName(account) ? { kind: "account", account } : { kind: "unknown" };
  }
  return isDeploymentName(head) ? { kind: "workspace", deployment: head } : { kind: "unknown" };
}

/** Host (with the request's port) of a console under `domain`. */
export function targetHost(target: ConsoleTarget, domain: string, port: string): string {
  switch (target.kind) {
    case "platform":
      return `platform.${domain}${port}`;
    case "account":
      return `${target.account}.admin.${domain}${port}`;
    case "workspace":
      return `${target.deployment}.${domain}${port}`;
  }
}

/** Origin of a console host, e.g. `http://dev.admin.localhost:3470`. */
export function targetOrigin(target: ConsoleTarget, domain: string, protocol: string, requestHost: string | null): string {
  return `${protocol}//${targetHost(target, domain, splitHost(requestHost).port)}`;
}

/** The request's own host, normalised as handoff codes bind it. */
export function normalHost(host: string | null | undefined): string {
  const { hostname, port } = splitHost(host);
  return `${hostname}${port}`;
}

/**
 * Absolute URL of `location` (a path, or already absolute) on the host the
 * browser used. Built from the Host header: Next normalises request.url's
 * host, which would send a console host's redirect to another host.
 */
export function onRequestHost(location: string, protocol: string, requestHost: string | null): URL {
  return new URL(location, `${protocol}//${normalHost(requestHost) || "localhost"}`);
}
