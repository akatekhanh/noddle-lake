import type { Metadata } from "next";
import { Suspense } from "react";
import { ComputePage } from "@/features/compute/compute-page";

export const metadata: Metadata = { title: "Compute" };

export default function Page() {
  return (
    <Suspense>
      <ComputePage />
    </Suspense>
  );
}
