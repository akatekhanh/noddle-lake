"use client";

import type { ReactNode } from "react";
import { Button, EmptyState } from "@/components/kit";
import { usePlatformPrincipal } from "@/features/platform/queries";
import { endPlatformSession } from "@/lib/session/session-actions";

/**
 * A calm page for a signed-in name that holds no staff role (platform
 * admin, billing admin, support or viewer; getPlatformPrincipal), instead
 * of a refusal on every call. While the
 * answer loads, or when the call fails, the pages render as usual: the
 * server checks every call regardless.
 */
export function PlatformGate({ children }: { children: ReactNode }) {
  const me = usePlatformPrincipal();
  if (me.isPending) return null;
  if (me.data && !me.data.platform_admin && me.data.roles.length === 0) {
    return (
      <div className="mx-auto max-w-lg py-16">
        <EmptyState
          kind="no-permission"
          title="Not a platform admin"
          description={
            <>
              <span className="font-medium text-ink">{me.data.name}</span> is signed in to the platform console but is not a platform admin. Platform
              admins are Noddle staff; account and workspace admins use the account console.
            </>
          }
          action={
            <Button size="sm" onClick={() => void endPlatformSession()}>
              Sign in as someone else
            </Button>
          }
        />
      </div>
    );
  }
  return <>{children}</>;
}
