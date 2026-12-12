import type { Metadata } from "next";
import { Suspense } from "react";
import { WorkflowsPage } from "@/features/workflows/list/workflows-page";

export const metadata: Metadata = { title: "Workflows" };

export default function Page() {
  return (
    <Suspense>
      <WorkflowsPage />
    </Suspense>
  );
}
