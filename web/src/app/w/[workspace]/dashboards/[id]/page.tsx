import type { Metadata } from "next";
import { Suspense } from "react";
import { DashboardViewer } from "@/features/dashboards/viewer/dashboard-viewer";

export const metadata: Metadata = { title: "Dashboard" };

type Props = { params: Promise<{ id: string }> };

export default async function Page({ params }: Props) {
  const { id } = await params;
  return (
    <Suspense>
      <DashboardViewer id={decodeURIComponent(id)} />
    </Suspense>
  );
}
