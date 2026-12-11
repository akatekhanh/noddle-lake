"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, EmptyState, ErrorBanner, navItems, PageBody, Skeleton } from "@/components/kit";
import { makeQueryClient } from "@/lib/api/query-client";
import { useCurrentPrincipal } from "@/lib/api/queries";
import { WORKSPACE_AREAS, workspaceRoot } from "./areas";
import { WorkspaceFooter } from "./workspace-footer";
import { WorkspaceRouteProvider } from "./workspace-context";

/**
 * The workspace console. It owns a query cache per workspace (mount it with
 * key={workspace}), so nothing cached in one workspace shows in another, and
 * it renders the area only after confirming the caller is a MEMBER
 * (getCurrentPrincipal lists its workspaces with levels) - an unknown or
 * foreign workspace gets an empty state, not a sign-out.
 */
export function WorkspaceShell({ workspace, children }: { workspace: string; children: ReactNode }) {
  const [client] = useState(() => makeQueryClient());
  return (
    <QueryClientProvider client={client}>
      <WorkspaceGate workspace={workspace}>{children}</WorkspaceGate>
    </QueryClientProvider>
  );
}

function WorkspaceGate({ workspace, children }: { workspace: string; children: ReactNode }) {
  const me = useCurrentPrincipal();
  const found = me.data?.workspaces.find((w) => w.name === workspace);
  const items = navItems(WORKSPACE_AREAS, workspaceRoot(workspace));
  const footer = (collapsed: boolean) => <WorkspaceFooter current={workspace} collapsed={collapsed} />;

  let body: ReactNode;
  if (found) body = <WorkspaceRouteProvider workspace={found}>{children}</WorkspaceRouteProvider>;
  else if (me.isPending) body = <PageBody><Skeleton className="h-8 w-64" /></PageBody>;
  else if (me.isError) body = <PageBody><ErrorBanner error={me.error} onRetry={() => void me.refetch()} /></PageBody>;
  else
    body = (
      <PageBody>
        <EmptyState
          kind="no-permission"
          title={`You are not a member of ${workspace}`}
          description="The workspace does not exist, or nobody added you to it. Pick one of your workspaces in the switcher."
        />
      </PageBody>
    );

  return (
    <ConsoleFrame consoleName={workspace} items={items} footer={footer}>
      {body}
    </ConsoleFrame>
  );
}
