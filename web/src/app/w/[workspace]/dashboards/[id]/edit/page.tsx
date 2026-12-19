import type { Metadata } from "next";
import { Suspense } from "react";
import { DashboardEditor } from "@/features/dashboards/editor/dashboard-editor";

export const metadata: Metadata = { title: "Edit dashboard" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <DashboardEditor id={decodeURIComponent(id)} />
    </Suspense>
  );
}
