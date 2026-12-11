import type { Metadata } from "next";
import { redirect } from "next/navigation";
import type { ReactNode } from "react";
import { AccountShell } from "@/consoles/account/account-shell";
import { readSession } from "@/lib/session/server-session";
import { SessionProvider } from "@/lib/session/session-context";

export const metadata: Metadata = { title: { default: "Account console", template: "%s - Account - Noddle Lake" } };

export default async function AccountLayout({ children }: { children: ReactNode }) {
  const session = await readSession();
  if (!session) redirect("/sign-in?next=/account");
  return (
    <SessionProvider session={session}>
      <AccountShell>{children}</AccountShell>
    </SessionProvider>
  );
}
