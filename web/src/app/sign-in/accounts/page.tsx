import type { Metadata } from "next";
import { cookies } from "next/headers";
import { redirect } from "next/navigation";
import { BrandMark } from "@/components/kit";
import { openPending, PENDING_COOKIE } from "@/lib/session/sso-flow";
import { AccountPicker } from "./account-picker";

export const metadata: Metadata = { title: "Choose an account" };

/**
 * The account picker (architecture.yaml#web_app.auth.sign_in): after a
 * sign-in on the bare domain, the accounts whose directory holds the
 * signed-in, verified email - never listed before sign-in. Choosing one
 * opens its console host.
 */
export default async function AccountPickerPage() {
  const pending = openPending((await cookies()).get(PENDING_COOKIE)?.value);
  if (!pending) redirect("/sign-in?error=state");
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <div className="w-full max-w-sm rounded-lg border border-border bg-surface p-6 shadow-pop">
        <BrandMark collapsed={false} />
        <h1 className="mt-5 text-base font-semibold text-ink">Choose an account</h1>
        <p className="mt-1 text-xs text-muted">Your email belongs to several accounts. Pick the one to open.</p>
        <AccountPicker accounts={pending.accounts} />
      </div>
    </div>
  );
}
