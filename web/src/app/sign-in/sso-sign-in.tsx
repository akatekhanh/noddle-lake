import { KeyRound } from "lucide-react";
import type { ReactNode } from "react";
import { BrandMark, Button } from "@/components/kit";

type Props = {
  /** Console named under the product mark, e.g. "Platform console". */
  consoleName?: string;
  /** "account" signs in through the accounts realm, "platform" through the staff realm. */
  console: "account" | "platform";
  /** The page asked for, inside this console. */
  next: string;
  /** One line under the title: what this host signs in to. */
  line: string;
  /** Why the user is here again (session ended, sign-in failed). */
  notice?: string | null;
  /** False when single sign-on is not configured on this server. */
  ready: boolean;
  /** Under the action, e.g. a link to the platform console. */
  footer?: ReactNode;
  /** The static dev-token form (LAKE_WEB_DEV_SIGN_IN=1 only). */
  children?: ReactNode;
};

/**
 * The sign-in card of every console (architecture.yaml#web_app.auth.sign_in):
 * one "Continue with SSO" action to the identity provider's hosted login
 * (GET /auth/login, a plain form - no script needed). No persona or role
 * picker: who signs in is the identity provider's business, what they may
 * do the account's grants.
 */
export function SsoSignIn({ consoleName, console: kind, next, line, notice, ready, footer, children }: Props) {
  return (
    <div className="w-full max-w-sm rounded-lg border border-border bg-surface p-6 shadow-pop">
      <BrandMark collapsed={false} console={consoleName} />
      <h1 className="mt-5 text-base font-semibold text-ink">Sign in</h1>
      <p className="mt-1 text-xs text-muted">{line}</p>
      {notice ? (
        <p role="status" className="mt-3 rounded-md border border-border bg-subtle px-2.5 py-1.5 text-xs text-foreground">
          {notice}
        </p>
      ) : null}
      <form action="/auth/login" method="get" className="mt-5">
        {kind === "platform" ? <input type="hidden" name="console" value="platform" /> : null}
        <input type="hidden" name="next" value={next} />
        <Button type="submit" variant="primary" icon={KeyRound} disabled={!ready} className="w-full">
          Continue with SSO
        </Button>
      </form>
      {ready ? null : <p className="mt-2 text-xs text-muted">Single sign-on is not configured on this server.</p>}
      {footer ? <div className="mt-4 text-xs text-muted">{footer}</div> : null}
      {children ? <div className="mt-5 border-t border-border pt-4">{children}</div> : null}
    </div>
  );
}
