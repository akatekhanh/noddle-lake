import type { Metadata } from "next";
import { Suspense } from "react";
import { RunDetail } from "@/features/workflows/run/run-detail";

export const metadata: Metadata = { title: "Workflow run" };

type Props = { params: Promise<{ id: string; runId: string }> };

export default async function Page({ params }: Props) {
  const { id, runId } = await params;
  return (
    <Suspense>
      <RunDetail workflowId={decodeURIComponent(id)} runId={decodeURIComponent(runId)} />
    </Suspense>
  );
}
