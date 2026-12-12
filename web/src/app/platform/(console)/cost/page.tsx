import type { Metadata } from "next";
import { Suspense } from "react";
import { PlatformCostPage } from "@/features/platform/ops/cost-page";

export const metadata: Metadata = { title: "Cost" };

export default function Page() {
  return (
    <Suspense>
      <PlatformCostPage />
    </Suspense>
  );
}
