import type { Metadata } from "next";
import { Suspense } from "react";
import { WorkflowEditor } from "@/features/workflows/editor/workflow-editor";

export const metadata: Metadata = { title: "Edit workflow" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <WorkflowEditor id={decodeURIComponent(id)} />
    </Suspense>
  );
}
