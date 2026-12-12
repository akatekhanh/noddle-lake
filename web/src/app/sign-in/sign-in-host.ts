// The account sign-in on a console host (architecture.yaml#web_app.hosts):
// what the form knows of its host, which dev users it offers, and the hints
// it sends so /auth/session can send the session to the right host.
import type { DevPersona } from "@/lib/session/dev-personas";
import type { SignInHints } from "@/lib/session/session-actions";

export type SignInHost = {
  /** bare: the bare domain (sends every session to its host); account / workspace: that console's host. */
  kind: "bare" | "account" | "workspace";
  /** Account host: the account, locked in the form. */
  account?: string;
  /** Workspace host: its deployment name. */
  deployment?: string;
  /** What an empty account means (LAKE_ACCOUNT_NAME). */
  bootstrapAccount: string;
  /** The platform host's sign-in. */
  platformUrl: string;
  /** Account host: the account of a session this host does not serve. */
  otherAccount?: string;
};

/** The dev users a host offers: an account host only its own account's. */
export function hostPersonas(personas: readonly DevPersona[], host: SignInHost): DevPersona[] {
  if (host.kind !== "account") return [...personas];
  return personas.filter((p) => (p.account ?? host.bootstrapAccount) === host.account);
}

/** A dev user opens its own console: its workspace, or the account console. */
export function hostHints(persona: DevPersona | null, next: string): SignInHints {
  if (persona?.workspace) return { workspace: persona.workspace, next };
  if (persona?.zone === "account") return { console: "account", next };
  return { next };
}

/** One line under the title saying what this host signs in to. */
export function hostLine(host: SignInHost): string {
  switch (host.kind) {
    case "account":
      return `Account console of ${host.account}. Workspaces open on their own hosts.`;
    case "workspace":
      return `Workspace host ${host.deployment}: signs in to this workspace only.`;
    case "bare":
      return "Each console has its own host; signing in opens yours.";
  }
}
