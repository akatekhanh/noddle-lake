import type { Metadata } from "next";
import { redirect } from "next/navigation";
import type { ReactNode } from "react";
import { PlatformShell } from "@/consoles/platform/platform-shell";
import { readPlatformSession } from "@/lib/session/server-session";

export const metadata: Metadata = { title: { default: "Platform console", template: "%s - Platform - Noddle Lake" } };

// Only the platform session opens this console; an account session alone
// is sent to the platform sign-in (src/proxy.ts does the same first).
export default async function PlatformLayout({ children }: { children: ReactNode }) {
  const session = await readPlatformSession();
  if (!session) redirect("/platform/sign-in?next=/platform");
  return <PlatformShell principal={session.principal}>{children}</PlatformShell>;
}
