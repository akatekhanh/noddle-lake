import type { Metadata } from "next";
import { WorkspaceHome } from "@/consoles/workspace/workspace-home";

export const metadata: Metadata = { title: "Home" };

/** The workspace console's start page (sign-in and the brand mark land here; the switcher opens the catalog). */
export default function Page() {
  return <WorkspaceHome />;
}
