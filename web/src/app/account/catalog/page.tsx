import type { Metadata } from "next";
import { Suspense } from "react";
import { MetastoresPage } from "@/features/account/catalog/metastores-page";

export const metadata: Metadata = { title: "Catalog" };

export default function Page() {
  return (
    <Suspense>
      <MetastoresPage />
    </Suspense>
  );
}
