import type { Metadata } from "next";
import { Suspense } from "react";
import { WorkflowEditor } from "@/features/workflows/editor/workflow-editor";

export const metadata: Metadata = { title: "New workflow" };

export default function Page() {
  return (
    <Suspense>
      <WorkflowEditor id={null} />
    </Suspense>
  );
}
