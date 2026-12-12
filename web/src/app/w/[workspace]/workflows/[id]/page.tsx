import type { Metadata } from "next";
import { Suspense } from "react";
import { WorkflowDetail } from "@/features/workflows/detail/workflow-detail";

export const metadata: Metadata = { title: "Workflow" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <WorkflowDetail id={decodeURIComponent(id)} />
    </Suspense>
  );
}
