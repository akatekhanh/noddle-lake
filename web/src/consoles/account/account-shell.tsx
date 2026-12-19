"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { Building2, LayoutDashboard, LogOut } from "lucide-react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { useState, type ReactNode } from "react";
import {
  ConsoleFrame,
  ConsoleSwitcher,
  EmptyState,
  ErrorBanner,
  navItems,
  PageBody,
  Skeleton,
  UserMenu,
  type CommandItem,
  type SwitchTarget,
} from "@/components/kit";
import { NoticeBanner } from "@/features/billing/notice-banner";
import { BILLING_HREF, isSuspensionError, SuspendedArea, SuspensionBanner, useBillingSuspension } from "@/features/billing/suspension";
import { makeQueryClient } from "@/lib/api/query-client";
import { useCurrentPrincipal, useIsAccountAdmin } from "@/lib/api/queries";
import { endSession } from "@/lib/session/session-actions";
import { useSession } from "@/lib/session/session-context";
import { levelHint } from "../workspace/level-hint";
import { workspaceRoot } from "../workspace/areas";
import { ACCOUNT_HINTS } from "../start/area-hints";
import { ConsoleStart } from "../start/console-start";
import { ACCOUNT_AREAS, ACCOUNT_ROOT } from "./areas";

/** The account console's landing page (its root redirects here); the start band shows above it. */
const LANDING = `${ACCOUNT_ROOT}/workspaces`;

/**
 * The account console: ACCOUNT_ADMIN only (business-spec admin_scopes).
 * Everyone else sees a pointer to their workspaces; the server refuses
 * account calls from them regardless. Its own query cache. An account
 * suspended for billing or at trial end keeps only its Billing area
 * (business-spec tenancy rules); a suspended account's other areas show the
 * suspension instead of failing requests.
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
  const suspension = useBillingSuspension(admin.data === true);
  const pathname = usePathname() ?? "";
  const chrome = useAccountChrome();
  const reason = suspension.reason;
  const areas = reason ? ACCOUNT_AREAS.filter((a) => a.id === "billing") : ACCOUNT_AREAS;
  const items = navItems(areas, ACCOUNT_ROOT);
  let body: ReactNode;
  if (admin.data && suspension.pending) body = <PageBody><Skeleton className="h-8 w-64" /></PageBody>;
  else if (admin.data && reason)
    body = (
      <>
        <SuspensionBanner reason={reason} />
        <NoticeBanner />
        {pathname.startsWith(BILLING_HREF) ? children : <PageBody><SuspendedArea reason={reason} /></PageBody>}
      </>
    );
  else if (admin.data)
    body = (
      <>
        <NoticeBanner />
        {pathname === LANDING ? <ConsoleStart items={items} hints={ACCOUNT_HINTS} skip={["workspaces"]} /> : null}
        {children}
      </>
    );
  else if (admin.isPending) body = <PageBody><Skeleton className="h-8 w-64" /></PageBody>;
  else if (isSuspensionError(admin.error)) body = <PageBody><SuspendedArea reason={null} /></PageBody>;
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
    <ConsoleFrame
      consoleName="Account console"
      items={items}
      switcher={chrome.switcher}
      user={chrome.user}
      commands={chrome.commands}
      recentScope={chrome.recentScope}
      homeHref={ACCOUNT_ROOT}
    >
      {body}
    </ConsoleFrame>
  );
}

/** Top-bar chrome: console switcher (account console + the caller's workspaces), user menu, palette entries. */
function useAccountChrome() {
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
  const commands: CommandItem[] = [
    ...targets
      .filter((t) => !t.current)
      .map((t) => ({ id: `switch:${t.id}`, label: `Workspace ${t.label}`, group: "Switch to", href: t.href, hint: t.hint, icon: Building2 })),
    { id: "session:sign-out", label: "Sign out", group: "Actions", icon: LogOut, onSelect: () => void endSession() },
  ];
  return {
    switcher: <ConsoleSwitcher variant="topbar" icon={LayoutDashboard} caption="Console" current="Account" targets={targets} />,
    user: <UserMenu variant="topbar" principal={principal} context={account ? `Account ${account}` : undefined} onSignOut={() => void endSession()} />,
    commands,
    recentScope: `account.${account ?? "-"}.${principal}`,
  };
}
