import type { Metadata } from "next";
import { Suspense } from "react";
import { FeatureSpecsPage } from "@/features/ai/feature-tables/feature-specs-page";

export const metadata: Metadata = { title: "Feature specs" };

export default function Page() {
  return (
    <Suspense>
      <FeatureSpecsPage />
    </Suspense>
  );
}
