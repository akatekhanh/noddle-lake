import type { Metadata } from "next";
import { Suspense } from "react";
import { DatabasesPage } from "@/features/oltp/databases-page";

export const metadata: Metadata = { title: "Databases" };

export default function Page() {
  return (
    <Suspense>
      <DatabasesPage />
    </Suspense>
  );
}
