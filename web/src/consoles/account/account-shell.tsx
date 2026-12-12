"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import Link from "next/link";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, ConsoleSwitcher, EmptyState, ErrorBanner, navItems, PageBody, Skeleton, UserMenu, type SwitchTarget } from "@/components/kit";
import { NoticeBanner } from "@/features/billing/notice-banner";
import { makeQueryClient } from "@/lib/api/query-client";
import { useCurrentPrincipal, useIsAccountAdmin } from "@/lib/api/queries";
import { endSession } from "@/lib/session/session-actions";
import { useSession } from "@/lib/session/session-context";
import { levelHint } from "../workspace/level-hint";
import { workspaceRoot } from "../workspace/areas";
import { ACCOUNT_AREAS, ACCOUNT_ROOT } from "./areas";

/**
 * The account console: ACCOUNT_ADMIN only (business-spec admin_scopes).
 * Everyone else sees a pointer to their workspaces; the server refuses
 * account calls from them regardless. Its own query cache.
 */
export function AccountShell({ children }: { children: ReactNode }) {
  const [client] = useState(() => makeQueryClient());
  return (
    <QueryClientProvider client={client}>
      <AccountGate>{children}</AccountGate>
    </QueryClientProvider>
  );
}

function AccountGate({ children }: { children: ReactNode }) {
  const admin = useIsAccountAdmin();
  const footer = (collapsed: boolean) => <AccountFooter collapsed={collapsed} />;
  let body: ReactNode;
  if (admin.data)
    body = (
      <>
        <NoticeBanner />
        {children}
      </>
    );
  else if (admin.isPending) body = <PageBody><Skeleton className="h-8 w-64" /></PageBody>;
  else if (admin.isError) body = <PageBody><ErrorBanner error={admin.error} onRetry={() => void admin.refetch()} /></PageBody>;
  else
    body = (
      <PageBody>
        <EmptyState
          kind="no-permission"
          title="The account console is for account admins"
          description="Your work happens in your workspaces."
          action={
            <Link href="/" className="text-[13px] font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
              Go to my workspaces
            </Link>
          }
        />
      </PageBody>
    );
  return (
    <ConsoleFrame consoleName="Account console" items={navItems(ACCOUNT_AREAS, ACCOUNT_ROOT)} footer={footer}>
      {body}
    </ConsoleFrame>
  );
}

function AccountFooter({ collapsed }: { collapsed: boolean }) {
  const { principal, account } = useSession();
  const me = useCurrentPrincipal();
  const targets: SwitchTarget[] = [
    { id: "account", label: "Account console", href: ACCOUNT_ROOT, current: true, group: "Account" },
    ...(me.data?.workspaces ?? []).map((w) => ({
      id: w.id,
      label: w.name,
      hint: levelHint(w.level),
      href: `${workspaceRoot(w.name)}/catalog`,
      current: false,
      group: "Your workspaces",
    })),
  ];
  return (
    <>
      <ConsoleSwitcher caption="Console" current="Account" targets={targets} collapsed={collapsed} />
      <UserMenu principal={principal} context={account ? `Account ${account}` : undefined} collapsed={collapsed} onSignOut={() => void endSession()} />
    </>
  );
}
