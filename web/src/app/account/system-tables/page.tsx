import type { Metadata } from "next";
import { Suspense } from "react";
import { SystemTablesPage } from "@/features/account/system-tables/system-tables-page";

export const metadata: Metadata = { title: "System tables" };

export default function Page() {
  return (
    <Suspense>
      <SystemTablesPage />
    </Suspense>
  );
}
