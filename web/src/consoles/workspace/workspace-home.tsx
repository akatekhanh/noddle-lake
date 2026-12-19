"use client";

import { Building2, Check } from "lucide-react";
import Link from "next/link";
import { Card, InitialsTile, navItems, PageBody, PageHeader, SkeletonRows, useConsoleRecent } from "@/components/kit";
import { useCurrentPrincipal } from "@/lib/api/queries";
import type { ProductId } from "@/lib/api/types";
import { WORKSPACE_HINTS } from "../start/area-hints";
import { QuickActions, quickActions, RecentCard } from "../start/start-blocks";
import { levelHint } from "./level-hint";
import { PRODUCT_LABEL, productAreas } from "./products";
import { useWorkspaceProduct, useWorkspaceRoute } from "./workspace-context";
import { workspaceRoot } from "./areas";

/**
 * The workspace console's start page (/w/<workspace>): quick actions for
 * the selected product's areas, the caller's recently opened pages and
 * objects (this browser's recent items), and the caller's workspaces. Real
 * data only: nothing here is sampled or invented.
 */
export function WorkspaceHome() {
  const { workspace, root } = useWorkspaceRoute();
  const products = useWorkspaceProduct();
  const product: ProductId = products?.product ?? "lakehouse";
  const items = navItems(productAreas(product), root);
  const recent = useConsoleRecent();
  const iconOf = (area: string | undefined) => items.find((i) => i.id === area)?.icon;
  const admin = workspace.level === "WORKSPACE_ADMIN";

  return (
    <PageBody>
      <PageHeader
        icon={<InitialsTile label={workspace.name} size="lg" tone="ink" />}
        title={workspace.name}
        description="Pick up where you left off, or start in one of this workspace's areas."
        facts={[
          { label: "Your level", value: admin ? "Workspace admin" : "Member" },
          { label: "Product", value: PRODUCT_LABEL[product], hidden: !products || products.enabled.length < 2 },
        ]}
      />
      <section aria-labelledby="ws-start" className="mb-5">
        <h2 id="ws-start" className="caps mb-2">
          Start
        </h2>
        <QuickActions label={`${PRODUCT_LABEL[product]} areas`} actions={quickActions(items, WORKSPACE_HINTS)} />
      </section>
      <div className="grid gap-4 lg:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
        <RecentCard items={recent} iconOf={iconOf} limit={8} />
        <YourWorkspaces current={workspace.name} />
      </div>
    </PageBody>
  );
}

/** The caller's workspaces (getCurrentPrincipal), the current one marked; each opens its catalog. */
function YourWorkspaces({ current }: { current: string }) {
  const me = useCurrentPrincipal();
  const workspaces = me.data?.workspaces ?? [];
  return (
    <Card title="Your workspaces" icon={Building2} count={me.data ? workspaces.length : undefined} flush>
      {me.isPending ? (
        <SkeletonRows rows={3} columns={2} />
      ) : (
        <ul className="divide-y divide-border/70">
          {workspaces.map((w) => {
            const here = w.name === current;
            const hint = levelHint(w.level);
            return (
              <li key={w.id}>
                <Link
                  href={here ? workspaceRoot(w.name) : `${workspaceRoot(w.name)}/catalog`}
                  aria-current={here ? "page" : undefined}
                  className="group/ws flex h-11 items-center gap-3 px-4 transition-colors hover:bg-subtle/70"
                >
                  <InitialsTile label={w.name} size="sm" tone={here ? "ink" : "subtle"} />
                  <span className="min-w-0 flex-1 truncate text-body font-medium text-foreground group-hover/ws:text-ink">{w.name}</span>
                  {hint ? <span className="shrink-0 rounded-full bg-subtle px-1.5 text-2xs leading-4 text-muted">{hint}</span> : null}
                  {here ? <Check aria-label="Current workspace" className="size-3.5 shrink-0 text-accent" /> : null}
                </Link>
              </li>
            );
          })}
        </ul>
      )}
    </Card>
  );
}
