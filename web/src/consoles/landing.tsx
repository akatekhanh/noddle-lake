"use client";

import { useRouter } from "next/navigation";
import { useEffect } from "react";
import { EmptyState, ErrorBanner, Skeleton } from "@/components/kit";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { endSession } from "@/lib/session/session-actions";
import { workspaceRoot } from "./workspace/areas";

/** Where a signed-in principal lands: account admins on /account, others in their first workspace. */
export function landingPath(isAdmin: boolean, workspaces: { name: string }[]): string | null {
  if (isAdmin) return "/account";
  const first = workspaces[0];
  return first ? `${workspaceRoot(first.name)}/catalog` : null;
}

export function Landing() {
  const router = useRouter();
  const me = useCurrentPrincipal();
  const target = me.data ? landingPath(me.data.account_admin, me.data.workspaces) : undefined;

  useEffect(() => {
    if (target) router.replace(target);
  }, [router, target]);

  return (
    <div className="flex min-h-dvh items-center justify-center px-4">
      {me.error ? (
        <ErrorBanner error={me.error} onRetry={() => void me.refetch()} />
      ) : target === null ? (
        <EmptyState
          kind="no-permission"
          title="You are not in any workspace"
          description="Ask an account admin to add you to a workspace, then sign in again."
          action={
            <button type="button" onClick={() => void endSession()} className="text-[13px] font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
              Sign out
            </button>
          }
        />
      ) : (
        <Skeleton className="h-6 w-48" />
      )}
    </div>
  );
}
