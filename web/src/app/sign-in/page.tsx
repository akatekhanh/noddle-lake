import type { Metadata } from "next";
import { headers } from "next/headers";
import { parseConsoleHost, targetOrigin, webDomain } from "@/lib/hosts/console-host";
import { bootstrapAccount } from "@/lib/hosts/host-session";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { readSession } from "@/lib/session/server-session";
import { safeNextPath } from "@/lib/session/request-guards";
import { SignInForm, type SignInHost } from "./sign-in-form";

export const metadata: Metadata = { title: "Development sign-in" };

type Props = { searchParams: Promise<{ next?: string; expired?: string }> };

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

export default async function SignInPage({ searchParams }: Props) {
  const { next, expired } = await searchParams;
  // Only same-origin paths of the account and workspace consoles are allowed as the post-sign-in target.
  const target = nextWithinConsole("account", safeNextPath(next));
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <SignInForm next={target} expired={expired === "1"} host={await signInHost()} />
    </div>
  );
}
