"use client";

import { QueryClientProvider } from "@tanstack/react-query";
import { usePathname, useRouter } from "next/navigation";
import { House } from "lucide-react";
import { useState, type ReactNode } from "react";
import { CommandSearchContext, ConsoleFrame, EmptyState, ErrorBanner, navItems, PageBody, Skeleton, type CommandItem, type NavItem } from "@/components/kit";
import { NoticeBanner } from "@/features/billing/notice-banner";
import { useObjectSearchSource } from "@/features/search/command-source";
import { makeQueryClient } from "@/lib/api/query-client";
import { useCurrentPrincipal } from "@/lib/api/queries";
import type { ProductId } from "@/lib/api/types";
import { workspaceRoot } from "./areas";
import { ProductSwitcher } from "./product-switcher";
import { areaOfPath, enabledProducts, PRODUCT_ICON, PRODUCT_LABEL, productAreaIds, productAreas, productsOfPath } from "./products";
import { useSelectedProduct, useWorkspaceProducts } from "./use-product";
import { useWorkspaceChrome } from "./workspace-chrome";
import { WorkspaceProductProvider, WorkspaceRouteProvider } from "./workspace-context";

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
  // Home (the workspace's start page) leads the nav; it has no group caption.
  const home: NavItem = { id: "home", label: "Home", href: root, icon: House, group: "" };
  const items = [home, ...navItems(productAreas(product), root)];
  const chrome = useWorkspaceChrome(workspace);
  // Phase 14: the palette's Objects section (searchObjects), for members only.
  const objectSearch = useObjectSearchSource(root);

  const switchTo = (next: ProductId) => {
    selectProduct(next);
    // Stay on an area the new product also shows (catalog, compute, settings); else open its home.
    const area = areaOfPath(pathname);
    if (area && productAreaIds(next).includes(area.id)) return;
    const home = productAreas(next)[0];
    if (home) router.push(`${root}/${home.path}`);
  };
  const productCommands: CommandItem[] =
    enabled.length > 1
      ? enabled
          .filter((p) => p !== product)
          .map((p) => ({ id: `product:${p}`, label: `${PRODUCT_LABEL[p]} platform`, group: "Switch to", icon: PRODUCT_ICON[p], onSelect: () => switchTo(p) }))
      : [];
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
        <WorkspaceProductProvider value={{ product, enabled, select: switchTo, known: !products.isPending }}>
          <NoticeBanner />
          {children}
        </WorkspaceProductProvider>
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
    <CommandSearchContext.Provider value={found ? objectSearch : null}>
      <ConsoleFrame
        consoleName={workspace}
        items={items}
        header={header}
        switcher={chrome.switcher}
        user={chrome.user}
        commands={[...productCommands, ...chrome.commands]}
        recentScope={chrome.recentScope}
        homeHref={root}
      >
        {body}
      </ConsoleFrame>
    </CommandSearchContext.Provider>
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
