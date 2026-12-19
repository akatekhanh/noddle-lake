import type { Metadata } from "next";
import { SsoSignIn } from "@/app/sign-in/sso-sign-in";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { oidcClient } from "@/lib/session/oidc";
import { safeNextPath } from "@/lib/session/request-guards";
import { isSignInError, SIGN_IN_ERRORS } from "@/lib/session/sso-flow";
import { devSignInEnabled } from "@/lib/session/sso-session";
import { PlatformSignInForm } from "./platform-sign-in-form";

export const metadata: Metadata = { title: "Platform sign-in" };

type Props = { searchParams: Promise<{ next?: string; expired?: string; error?: string }> };

/**
 * Sign-in of the platform console (ADR-024): single sign-on through the
 * staff realm of the identity provider, its own session kind; the static
 * dev-token form only with LAKE_WEB_DEV_SIGN_IN=1.
 */
export default async function PlatformSignInPage({ searchParams }: Props) {
  const { next, expired, error } = await searchParams;
  // Only same-origin paths inside the platform console are allowed as the post-sign-in target.
  const target = nextWithinConsole("platform", safeNextPath(next));
  const notice = isSignInError(error) ? SIGN_IN_ERRORS[error] : expired === "1" ? "Your session ended. Sign in again to continue." : null;
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <SsoSignIn
        consoleName="Platform console"
        console="platform"
        next={target}
        line="For platform staff only. Manages accounts as records; it never opens an account's data, identities, jobs or audit log."
        notice={notice}
        ready={oidcClient("staff") !== null}
      >
        {devSignInEnabled() ? <PlatformSignInForm next={target} /> : null}
      </SsoSignIn>
    </div>
  );
}
