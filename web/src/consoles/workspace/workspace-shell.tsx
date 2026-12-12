"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { usePathname, useRouter } from "next/navigation";
import { useState, type ReactNode } from "react";
import { ConsoleFrame, EmptyState, ErrorBanner, navItems, PageBody, Skeleton } from "@/components/kit";
import { NoticeBanner } from "@/features/billing/notice-banner";
import { makeQueryClient } from "@/lib/api/query-client";
import { useCurrentPrincipal } from "@/lib/api/queries";
import type { ProductId } from "@/lib/api/types";
import { workspaceRoot } from "./areas";
import { ProductSwitcher } from "./product-switcher";
import { areaOfPath, enabledProducts, PRODUCT_LABEL, productAreaIds, productAreas, productsOfPath } from "./products";
import { useSelectedProduct, useWorkspaceProducts } from "./use-product";
import { WorkspaceFooter } from "./workspace-footer";
import { WorkspaceRouteProvider } from "./workspace-context";

/**
 * The workspace console. It owns a query cache per workspace (mount it with
 * key={workspace}), so nothing cached in one workspace shows in another, and
 * it renders the area only after confirming the caller is a MEMBER
 * (getCurrentPrincipal lists its workspaces with levels) - an unknown or
 * foreign workspace gets an empty state, not a sign-out. Its navigation is
 * the selected product's (business-spec products); the product switcher
 * shows only when the workspace has more than one product.
 */
export function WorkspaceShell({ workspace, children }: { workspace: string; children: ReactNode }) {
  const [client] = useState(() => makeQueryClient());
  return (
    <QueryClientProvider client={client}>
      <WorkspaceGate workspace={workspace}>{children}</WorkspaceGate>
    </QueryClientProvider>
  );
}

const LOADING_PRODUCTS: ProductId[] = ["lakehouse"];

function WorkspaceGate({ workspace, children }: { workspace: string; children: ReactNode }) {
  const me = useCurrentPrincipal();
  const found = me.data?.workspaces.find((w) => w.name === workspace);
  const products = useWorkspaceProducts(workspace, Boolean(found));
  const pathname = usePathname();
  // Until the products are known, only the product that owns this page (an AI
  // page keeps the AI nav; no switcher flash); both if /me fails.
  const loading = productsOfPath(pathname).slice(0, 1);
  const enabled = products.data ?? (products.isError ? enabledProducts(null) : loading.length > 0 ? loading : LOADING_PRODUCTS);
  const [product, selectProduct] = useSelectedProduct(workspace, enabled, products.isSuccess);
  const router = useRouter();
  const root = workspaceRoot(workspace);
  const items = navItems(productAreas(product), root);
  const footer = (collapsed: boolean) => <WorkspaceFooter current={workspace} collapsed={collapsed} />;

  const switchTo = (next: ProductId) => {
    selectProduct(next);
    // Stay on an area the new product also shows (catalog, compute, settings); else open its home.
    const area = areaOfPath(pathname);
    if (area && productAreaIds(next).includes(area.id)) return;
    const home = productAreas(next)[0];
    if (home) router.push(`${root}/${home.path}`);
  };
  const header =
    enabled.length > 1 ? (collapsed: boolean) => <ProductSwitcher products={enabled} selected={product} onSelect={switchTo} collapsed={collapsed} /> : undefined;

  // An area of a product this workspace does not have (known only once its products are).
  const owners = productsOfPath(pathname);
  const missing = products.isSuccess && owners.length > 0 && !owners.some((p) => enabled.includes(p)) ? owners[0]! : null;

  let body: ReactNode;
  if (found && missing) body = <ProductNotEnabled product={missing} />;
  else if (found)
    body = (
      <WorkspaceRouteProvider workspace={found}>
        <NoticeBanner />
        {children}
      </WorkspaceRouteProvider>
    );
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
    <ConsoleFrame consoleName={workspace} items={items} footer={footer} header={header}>
      {body}
    </ConsoleFrame>
  );
}

function ProductNotEnabled({ product }: { product: ProductId }) {
  return (
    <PageBody>
      <EmptyState
        kind="no-permission"
        title={`The ${PRODUCT_LABEL[product]} platform is not enabled for this workspace`}
        description="An account admin decides which products a workspace has, within what the account bought."
      />
    </PageBody>
  );
}
