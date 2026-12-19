// The account sign-in on a console host (architecture.yaml#web_app.hosts):
// what the sign-in page knows of its host and the line that says what it
// signs in to.

export type SignInHost = {
  /** bare: the bare domain (sends every session to its host); account / workspace: that console's host. */
  kind: "bare" | "account" | "workspace";
  /** Account host: the account, locked in the dev form. */
  account?: string;
  /** Workspace host: its deployment name. */
  deployment?: string;
  /** What an empty account means in the dev form (LAKE_ACCOUNT_NAME). */
  bootstrapAccount: string;
  /** The platform host's sign-in. */
  platformUrl: string;
  /** Account host: the account of a session this host does not serve. */
  otherAccount?: string;
};

/** One line under the title saying what this host signs in to. */
export function hostLine(host: SignInHost | undefined): string {
  switch (host?.kind) {
    case "account":
      return `Account console of ${host.account}. You sign in with your organization's single sign-on.`;
    case "workspace":
      return `Workspace ${host.deployment}. You sign in with your organization's single sign-on.`;
    case "bare":
      return "Sign in with single sign-on, then choose your account if you belong to several.";
    default:
      return "Sign in to the account and workspace consoles with single sign-on.";
  }
}
