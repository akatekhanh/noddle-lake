import type { Metadata } from "next";
import { Suspense } from "react";
import { JobsPage } from "@/features/jobs/jobs-page";

export const metadata: Metadata = { title: "Jobs" };

export default function Page() {
  return (
    <Suspense>
      <JobsPage />
    </Suspense>
  );
}
