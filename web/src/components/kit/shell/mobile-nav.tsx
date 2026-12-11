"use client";

import * as RadixDialog from "@radix-ui/react-dialog";
import { Menu } from "lucide-react";
import { useState, type ComponentProps } from "react";
import { Button } from "../button";
import { BrandMark } from "./brand-mark";
import { Sidebar } from "./sidebar";

type Props = Omit<ComponentProps<typeof Sidebar>, "collapsed" | "onToggle" | "onNavigate">;

/** Top bar with a drawer for the sidebar, below the md breakpoint. */
export function MobileNav(props: Props) {
  const [open, setOpen] = useState(false);
  return (
    <div className="flex h-11 shrink-0 items-center gap-2 border-b border-parchment bg-background px-3 md:hidden">
      <RadixDialog.Root open={open} onOpenChange={setOpen}>
        <RadixDialog.Trigger asChild>
          <Button variant="ghost" size="sm" iconOnly icon={Menu} aria-label="Open navigation" />
        </RadixDialog.Trigger>
        <RadixDialog.Portal>
          <RadixDialog.Overlay className="fixed inset-0 z-40 bg-ink/30" />
          <RadixDialog.Content className="fixed inset-y-0 left-0 z-50 w-64 max-w-[85vw] border-r border-parchment bg-background focus:outline-none">
            <RadixDialog.Title className="sr-only">Navigation</RadixDialog.Title>
            <RadixDialog.Description className="sr-only">Console areas and account</RadixDialog.Description>
            <Sidebar {...props} collapsed={false} onNavigate={() => setOpen(false)} />
          </RadixDialog.Content>
        </RadixDialog.Portal>
      </RadixDialog.Root>
      <BrandMark collapsed={false} console={props.consoleName} />
    </div>
  );
}
