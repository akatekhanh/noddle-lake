import type { Metadata } from "next";
import { Suspense } from "react";
import { PlatformStaffPage } from "@/features/platform/ops/staff-page";

export const metadata: Metadata = { title: "Staff" };

export default function Page() {
  return (
    <Suspense>
      <PlatformStaffPage />
    </Suspense>
  );
}
