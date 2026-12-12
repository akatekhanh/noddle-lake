"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { ChevronDown, type LucideIcon } from "lucide-react";
import { Button, type ButtonSize, type ButtonVariant } from "./button";

export type MenuAction = { label: string; icon?: LucideIcon; onSelect: () => void; disabled?: boolean };

type Props = {
  label: string;
  icon?: LucideIcon;
  items: MenuAction[];
  variant?: ButtonVariant;
  size?: ButtonSize;
  disabled?: boolean;
  align?: "start" | "end";
};

const ITEM = "flex h-7 cursor-default items-center gap-2 rounded px-2 text-[13px] text-foreground outline-none data-[disabled]:opacity-50 data-[highlighted]:bg-subtle";

/** A button that opens a short list of actions (e.g. export formats). */
export function MenuButton({ label, icon, items, variant = "secondary", size = "sm", disabled = false, align = "end" }: Props) {
  return (
    <Menu.Root>
      <Menu.Trigger asChild disabled={disabled}>
        <Button variant={variant} size={size} icon={icon} disabled={disabled}>
          {label}
          <ChevronDown aria-hidden className="-mr-0.5 size-3.5 text-muted" />
        </Button>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content align={align} sideOffset={4} className="z-50 min-w-44 rounded-md border border-border bg-surface p-1 shadow-pop">
          {items.map((item) => (
            <Menu.Item key={item.label} disabled={item.disabled} onSelect={item.onSelect} className={ITEM}>
              {item.icon ? <item.icon aria-hidden className="size-3.5 text-ink" /> : null}
              {item.label}
            </Menu.Item>
          ))}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
