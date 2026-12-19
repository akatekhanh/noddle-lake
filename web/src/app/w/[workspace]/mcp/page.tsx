import type { Metadata } from "next";
import { Suspense } from "react";
import { McpPage } from "@/features/ai/mcp/mcp-page";

export const metadata: Metadata = { title: "MCP servers" };

export default function Page() {
  return (
    <Suspense>
      <McpPage />
    </Suspense>
  );
}
