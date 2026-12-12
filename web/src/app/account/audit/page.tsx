import type { Metadata } from "next";
import { Suspense } from "react";
import { AccountAuditPage } from "@/features/account/audit/audit-page";

export const metadata: Metadata = { title: "Audit log" };

export default function Page() {
  return (
    <Suspense>
      <AccountAuditPage />
    </Suspense>
  );
}
