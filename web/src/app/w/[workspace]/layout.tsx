import { redirect } from "next/navigation";
import type { ReactNode } from "react";
import { WorkspaceShell } from "@/consoles/workspace/workspace-shell";
import { decodeSegment } from "@/features/catalog/paths";
import { readSession } from "@/lib/session/server-session";
import { SessionProvider } from "@/lib/session/session-context";

type Props = { children: ReactNode; params: Promise<{ workspace: string }> };

export default async function WorkspaceLayout({ children, params }: Props) {
  const session = await readSession();
  if (!session) redirect("/sign-in");
  const workspace = decodeSegment((await params).workspace) ?? "";
  return (
    <SessionProvider session={session}>
      <WorkspaceShell key={workspace} workspace={workspace}>
        {children}
      </WorkspaceShell>
    </SessionProvider>
  );
}
