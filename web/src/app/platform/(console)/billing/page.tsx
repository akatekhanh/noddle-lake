import type { Metadata } from "next";
import { Suspense } from "react";
import { PlatformBillingPage } from "@/features/platform/ops/billing-page";

export const metadata: Metadata = { title: "Billing" };

export default function Page() {
  return (
    <Suspense>
      <PlatformBillingPage />
    </Suspense>
  );
}
