import type { Metadata } from "next";
import { Suspense } from "react";
import { PlatformFleetPage } from "@/features/platform/ops/fleet-page";

export const metadata: Metadata = { title: "Fleet" };

export default function Page() {
  return (
    <Suspense>
      <PlatformFleetPage />
    </Suspense>
  );
}
