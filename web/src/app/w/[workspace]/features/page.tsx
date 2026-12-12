import type { Metadata } from "next";
import { Suspense } from "react";
import { FeatureTablesPage } from "@/features/ai/feature-tables/feature-tables-page";

export const metadata: Metadata = { title: "Feature tables" };

export default function Page() {
  return (
    <Suspense>
      <FeatureTablesPage />
    </Suspense>
  );
}
