import type { Metadata } from "next";
import { Suspense } from "react";
import { PlatformSupportPage } from "@/features/platform/ops/support-page";

export const metadata: Metadata = { title: "Support" };

export default function Page() {
  return (
    <Suspense>
      <PlatformSupportPage />
    </Suspense>
  );
}
