"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { Menu } from "lucide-react";
import { useState, type ComponentProps } from "react";
import { Button } from "../button";
import { Sidebar } from "./sidebar";

type Props = Omit<ComponentProps<typeof Sidebar>, "collapsed" | "onToggle" | "onNavigate">;

/** Hamburger and navigation drawer below the md breakpoint (lives in the top bar). */
export function MobileNav(props: Props) {
  const [open, setOpen] = useState(false);
  return (
    <RadixDialog.Root open={open} onOpenChange={setOpen}>
      <RadixDialog.Trigger asChild>
        <Button variant="ghost" size="sm" iconOnly icon={Menu} aria-label="Open navigation" tooltip={false} className="md:hidden" />
      </RadixDialog.Trigger>
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30 motion-safe:animate-fade-in" />
        <RadixDialog.Content className="fixed inset-y-0 left-0 z-50 w-64 max-w-[85vw] border-r border-border bg-surface shadow-panel focus:outline-none">
          <RadixDialog.Title className="sr-only">Navigation</RadixDialog.Title>
          <RadixDialog.Description className="sr-only">Console areas and account</RadixDialog.Description>
          <Sidebar {...props} collapsed={false} onNavigate={() => setOpen(false)} />
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
