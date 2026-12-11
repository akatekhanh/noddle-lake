import { Suspense, type ReactNode } from "react";
import { CatalogExplorer } from "@/features/catalog/explorer/catalog-explorer";

export default function CatalogLayout({ children }: { children: ReactNode }) {
  return (
    <Suspense>
      <CatalogExplorer>{children}</CatalogExplorer>
    </Suspense>
  );
}
