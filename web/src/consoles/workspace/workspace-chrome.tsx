"use client";

import { Building2, LayoutDashboard, LogOut } from "lucide-react";
import { ConsoleSwitcher, UserMenu, type CommandItem, type SwitchTarget } from "@/components/kit";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { endSession } from "@/lib/session/session-actions";
import { useSession } from "@/lib/session/session-context";
import { workspaceRoot } from "./areas";
import { levelHint } from "./level-hint";

/**
 * Top-bar chrome of the workspace console: the switcher (the caller's
 * workspaces with levels, the account console for account admins), the
 * user menu, and the same targets as command palette entries.
 */
export function useWorkspaceChrome(current: string) {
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

  const commands: CommandItem[] = [
    ...targets
      .filter((t) => !t.current)
      .map((t) => ({
        id: `switch:${t.id}`,
        label: t.id === "account" ? "Account console" : `Workspace ${t.label}`,
        group: "Switch to",
        href: t.href,
        hint: t.hint,
        icon: t.id === "account" ? LayoutDashboard : Building2,
      })),
    { id: "session:sign-out", label: "Sign out", group: "Actions", icon: LogOut, onSelect: () => void endSession() },
  ];

  return {
    switcher: <ConsoleSwitcher variant="topbar" tile="initials" caption="Workspace" current={current} targets={targets} />,
    user: <UserMenu variant="topbar" principal={principal} context={account ? `Account ${account}` : undefined} onSignOut={() => void endSession()} />,
    commands,
    recentScope: `ws.${account ?? "-"}.${principal}.${current}`,
  };
}
