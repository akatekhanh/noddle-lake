import type { Metadata } from "next";
import { Suspense } from "react";
import { PlaygroundPage } from "@/features/ai/playground/playground-page";

export const metadata: Metadata = { title: "Playground" };

export default function Page() {
  return (
    <Suspense>
      <PlaygroundPage />
    </Suspense>
  );
}
