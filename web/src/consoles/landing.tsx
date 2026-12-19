"use client";

import { useRouter } from "next/navigation";
import { useEffect } from "react";
import { Button, EmptyState, ErrorBanner, LakeMark, Skeleton } from "@/components/kit";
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
    <div className="flex min-h-dvh flex-col items-center justify-center gap-6 bg-background px-4">
      <LakeMark className="size-9" />
      <div className="w-full max-w-md">
        {me.error ? (
          <ErrorBanner error={me.error} onRetry={() => void me.refetch()} />
        ) : target === null ? (
          <div className="rounded-xl border border-border bg-surface shadow-card">
            <EmptyState
              kind="no-permission"
              title="You are not in any workspace"
              description="Ask an account admin to add you to a workspace, then sign in again."
              action={
                <Button size="sm" onClick={() => void endSession()}>
                  Sign out
                </Button>
              }
            />
          </div>
        ) : (
          <div role="status" aria-label="Opening your console" className="flex flex-col items-center gap-2">
            <Skeleton className="h-3 w-48" />
            <Skeleton className="h-3 w-32" />
          </div>
        )}
      </div>
    </div>
  );
}
