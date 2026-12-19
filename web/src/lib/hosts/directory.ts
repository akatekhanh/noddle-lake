// Server-side lookups behind the console hosts: which workspaces a session
// may open and their deployment names, from getCurrentPrincipal (/me) at
// account level. /me passes the entitlement gate and names every workspace
// the caller is a MEMBER of, so it settles both "is this workspace host the
// session's" and "which host serves workspace <name>". Short in-process
// cache; a miss is fetched again once, so a workspace created a moment ago
// is found.
import { formatDevToken, type DevSession } from "@/lib/session/dev-token";

export type DirectoryWorkspace = { id: string; name: string; deployment_name: string };
export type Directory = { name: string | null; account_admin: boolean; workspaces: DirectoryWorkspace[] };
/**
 * A session as the directory sees it: its principal and account, and the
 * Authorization value to call with - a platform token at account level for
 * an identity-provider session; absent, the dev token of the principal.
 */
export type AccountSession = DevSession & { account: string; bearer?: string };

const TTL_MS = 15_000;
const CACHE = Symbol.for("noddle-lake.web.directory");
type Entry = { at: number; value: Directory };

function cache(): Map<string, Entry> {
  const holder = globalThis as typeof globalThis & { [CACHE]?: Map<string, Entry> };
  holder[CACHE] ??= new Map();
  return holder[CACHE];
}

export function metastoreUrl(): string {
  return process.env.LAKE_METASTORE_URL ?? "http://127.0.0.1:8480";
}

/** Result of /me for a session: the directory, or why there is none. */
export type Lookup = { ok: true; directory: Directory } | { ok: false; status: number; message: string };

async function fetchDirectory(session: AccountSession): Promise<Lookup> {
  let response: Response;
  try {
    response = await fetch(new URL("/api/1.0/lake/me", metastoreUrl()), {
      headers: { authorization: session.bearer ?? `Bearer ${formatDevToken(session, null)}` },
      cache: "no-store",
    });
  } catch {
    return { ok: false, status: 503, message: "TEMPORARILY_UNAVAILABLE: the metastore did not answer." };
  }
  const body = (await response.json().catch(() => ({}))) as { message?: string; name?: unknown; account_admin?: unknown; workspaces?: unknown };
  if (!response.ok) return { ok: false, status: response.status, message: body.message ?? `HTTP ${response.status}` };
  const workspaces = Array.isArray(body.workspaces) ? (body.workspaces as Partial<DirectoryWorkspace>[]) : [];
  return {
    ok: true,
    directory: {
      name: typeof body.name === "string" ? body.name : null,
      account_admin: body.account_admin === true,
      workspaces: workspaces
        .filter((w): w is DirectoryWorkspace => typeof w.name === "string" && typeof w.deployment_name === "string")
        .map(({ id, name, deployment_name }) => ({ id: String(id), name, deployment_name })),
    },
  };
}

/** The session's directory; `fresh` skips the cache. */
export async function lookup(session: AccountSession, fresh = false): Promise<Lookup> {
  const key = `${session.bearer ? "sso" : "dev"}:${session.account}/${session.principal}`;
  const hit = cache().get(key);
  if (!fresh && hit && Date.now() - hit.at < TTL_MS) return { ok: true, directory: hit.value };
  const result = await fetchDirectory(session);
  if (result.ok) cache().set(key, { at: Date.now(), value: result.directory });
  return result;
}

/** The workspace `match` picks from the session's directory, fetched again once on a miss. */
export async function findWorkspace(session: AccountSession, match: (w: DirectoryWorkspace) => boolean): Promise<DirectoryWorkspace | null> {
  for (const fresh of [false, true]) {
    const result = await lookup(session, fresh);
    if (!result.ok) return null;
    const found = result.directory.workspaces.find(match);
    if (found) return found;
  }
  return null;
}
