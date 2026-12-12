"use client";

import { useQuery } from "@tanstack/react-query";
import { usePathname } from "next/navigation";
import { useEffect, useRef } from "react";
import { usePersistentValue } from "@/components/kit";
import { getWorkspaceProducts } from "@/lib/api/endpoints/workspaces";
import type { ProductId } from "@/lib/api/types";
import { useSession } from "@/lib/session/session-context";
import { enabledProducts, productsOfPath } from "./products";

/** Products enabled for the workspace of this console (a member-only call; run it once membership is known). */
export function useWorkspaceProducts(workspace: string, enabled: boolean) {
  return useQuery({
    queryKey: ["me", "products", workspace] as const,
    queryFn: getWorkspaceProducts,
    enabled,
    staleTime: 60_000,
    select: enabledProducts,
  });
}

function storageKey(account: string | null, principal: string, workspace: string): string {
  return `lake.product.${account ?? "-"}.${principal}.${workspace}`;
}

/**
 * The selected product of the workspace console, remembered per user and
 * workspace (localStorage). A deep link to an area that only another
 * enabled product shows selects that product, and is remembered too - once
 * the workspace's products are `known`, so a first paint with the
 * lakehouse-only loading state never overwrites the remembered choice.
 */
export function useSelectedProduct(workspace: string, enabled: ProductId[], known: boolean): [ProductId, (product: ProductId) => void] {
  const { principal, account } = useSession();
  const pathname = usePathname();
  const [stored, store] = usePersistentValue(storageKey(account, principal, workspace));
  const owners = productsOfPath(pathname).filter((p) => enabled.includes(p));
  const storedProduct = enabled.find((p) => p === stored) ?? null;
  // Keep the remembered product when the area is in it; otherwise the area decides.
  const fromRoute = owners.length > 0 && !(storedProduct && owners.includes(storedProduct)) ? owners[0]! : null;
  const selected = fromRoute ?? storedProduct ?? enabled[0] ?? "lakehouse";

  // Remember the route's product once per path arrived at, not on every
  // change of the stored value: the switcher stores the new product before
  // its navigation lands, and the old path must not write the old one back.
  const synced = useRef<string | null>(null);
  useEffect(() => {
    if (!known || synced.current === pathname) return;
    synced.current = pathname;
    if (fromRoute && fromRoute !== stored) store(fromRoute);
  }, [known, pathname, fromRoute, stored, store]);

  return [selected, store as (product: ProductId) => void];
}
