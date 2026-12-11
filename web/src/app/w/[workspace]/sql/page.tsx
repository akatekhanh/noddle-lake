import type { Metadata } from "next";
import { Suspense } from "react";
import { SqlWorkbench } from "@/features/sql/sql-workbench";

export const metadata: Metadata = { title: "SQL" };

export default function Page() {
  return (
    <Suspense>
      <SqlWorkbench />
    </Suspense>
  );
}
