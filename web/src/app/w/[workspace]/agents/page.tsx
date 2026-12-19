import type { Metadata } from "next";
import { Suspense } from "react";
import { AgentsPage } from "@/features/ai/agents/agents-page";

export const metadata: Metadata = { title: "Agents" };

export default function Page() {
  return (
    <Suspense>
      <AgentsPage />
    </Suspense>
  );
}
