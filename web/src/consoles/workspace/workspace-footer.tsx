"use client";

import { ConsoleSwitcher, UserMenu, type SwitchTarget } from "@/components/kit";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { endSession } from "@/lib/session/session-actions";
import { useSession } from "@/lib/session/session-context";
import { workspaceRoot } from "./areas";
import { levelHint } from "./level-hint";

/** Sidebar footer: switcher (caller's workspaces with levels, account console for admins) and user menu. */
export function WorkspaceFooter({ current, collapsed }: { current: string; collapsed: boolean }) {
  const { principal, account } = useSession();
  const me = useCurrentPrincipal();
  const targets: SwitchTarget[] = (me.data?.workspaces ?? []).map((w) => ({
    id: w.id,
    label: w.name,
    href: `${workspaceRoot(w.name)}/catalog`,
    current: w.name === current,
    group: "Your workspaces",
    hint: levelHint(w.level),
  }));
  if (me.data?.account_admin) targets.push({ id: "account", label: "Account console", href: "/account", current: false, group: "Account" });
  return (
    <>
      <ConsoleSwitcher caption="Workspace" current={current} targets={targets} collapsed={collapsed} />
      <UserMenu principal={principal} context={account ? `Account ${account}` : undefined} collapsed={collapsed} onSignOut={() => void endSession()} />
    </>
  );
}
