import type { Metadata } from "next";
import { headers } from "next/headers";
import { parseConsoleHost, targetOrigin, webDomain } from "@/lib/hosts/console-host";
import { bootstrapAccount } from "@/lib/hosts/host-session";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { oidcClient } from "@/lib/session/oidc";
import { readSession } from "@/lib/session/server-session";
import { safeNextPath } from "@/lib/session/request-guards";
import { isSignInError, SIGN_IN_ERRORS } from "@/lib/session/sso-flow";
import { devSignInEnabled } from "@/lib/session/sso-session";
import { SignInForm, type SignInHost } from "./sign-in-form";
import { hostLine } from "./sign-in-host";
import { SsoSignIn } from "./sso-sign-in";

export const metadata: Metadata = { title: "Sign in" };

type Props = { searchParams: Promise<{ next?: string; expired?: string; error?: string }> };

/** The console host this sign-in serves (architecture.yaml#web_app.hosts), or undefined on a single host. */
async function signInHost(): Promise<SignInHost | undefined> {
  const domain = webDomain();
  const store = await headers();
  const requestHost = store.get("host");
  const host = parseConsoleHost(requestHost, domain);
  if (!domain || (host.kind !== "bare" && host.kind !== "account" && host.kind !== "workspace")) return undefined;
  const protocol = store.get("x-forwarded-proto") === "https" ? "https:" : "http:";
  const session = await readSession();
  const sessionAccount = session ? (session.account ?? bootstrapAccount()) : null;
  return {
    kind: host.kind,
    account: host.kind === "account" ? host.account : undefined,
    deployment: host.kind === "workspace" ? host.deployment : undefined,
    bootstrapAccount: bootstrapAccount(),
    platformUrl: `${targetOrigin({ kind: "platform" }, domain, protocol, requestHost)}/platform/sign-in`,
    otherAccount: host.kind === "account" && sessionAccount !== null && sessionAccount !== host.account ? sessionAccount : undefined,
  };
}

function noticeOf(host: SignInHost | undefined, expired: boolean, error: string | undefined): string | null {
  if (isSignInError(error)) return SIGN_IN_ERRORS[error];
  if (expired) return "Your session ended. Sign in again to continue.";
  if (host?.otherAccount) return `You are signed in to account ${host.otherAccount}, which this console does not serve.`;
  return null;
}

/**
 * Sign-in of the account and workspace consoles: single sign-on through the
 * identity provider (ADR-016), and nothing else unless LAKE_WEB_DEV_SIGN_IN=1
 * adds the static dev-token form.
 */
export default async function SignInPage({ searchParams }: Props) {
  const { next, expired, error } = await searchParams;
  // Only same-origin paths of the account and workspace consoles are allowed as the post-sign-in target.
  const target = nextWithinConsole("account", safeNextPath(next));
  const host = await signInHost();
  const platformLink =
    host?.kind === "bare" ? (
      <>
        Platform staff sign in on the{" "}
        <a href={host.platformUrl} className="font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
          platform console
        </a>
        .
      </>
    ) : null;
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <SsoSignIn
        console="account"
        next={target}
        line={hostLine(host)}
        notice={noticeOf(host, expired === "1", error)}
        ready={oidcClient("accounts") !== null}
        footer={platformLink}
      >
        {devSignInEnabled() ? <SignInForm next={target} host={host} /> : null}
      </SsoSignIn>
    </div>
  );
}
