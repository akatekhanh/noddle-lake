"use client";

import * as Menu from "@radix-ui/react-dropdown-menu";
import { ChevronDown, MoreHorizontal, type LucideIcon } from "lucide-react";
import { Fragment } from "react";
import { Button, type ButtonSize, type ButtonVariant } from "./button";
import { cn } from "./cn";
import { Kbd } from "./kbd";

export type MenuAction = {
  label: string;
  icon?: LucideIcon;
  onSelect: () => void;
  disabled?: boolean;
  /** destructive: revoke, delete (destructive text). */
  tone?: "default" | "destructive";
  /** Shortcut hint, e.g. ["Mod", "C"]. */
  shortcut?: string[];
  /** Draws a separator above this item. */
  separatorBefore?: boolean;
};

type Props = {
  /** Button text, or the accessible name of an icon-only trigger. */
  label: string;
  icon?: LucideIcon;
  items: MenuAction[];
  variant?: ButtonVariant;
  size?: ButtonSize;
  disabled?: boolean;
  align?: "start" | "end";
  /** Icon-only trigger (row actions): `icon` or a "more" glyph, `label` as its name. */
  iconOnly?: boolean;
};

const ITEM = "flex h-8 cursor-default items-center gap-2 rounded-md px-2 text-body outline-none data-[disabled]:opacity-50";

/** A button that opens a short list of actions (export formats, row actions). */
export function MenuButton({ label, icon, items, variant = "secondary", size = "sm", disabled = false, align = "end", iconOnly = false }: Props) {
  return (
    <Menu.Root>
      <Menu.Trigger asChild disabled={disabled}>
        {iconOnly ? (
          <Button variant={variant} size={size} iconOnly icon={icon ?? MoreHorizontal} aria-label={label} disabled={disabled} />
        ) : (
          <Button variant={variant} size={size} icon={icon} disabled={disabled}>
            {label}
            <ChevronDown aria-hidden className="-mr-0.5 size-3.5 text-muted" />
          </Button>
        )}
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content align={align} sideOffset={4} className="z-50 min-w-44 rounded-lg border border-border bg-surface p-1 shadow-pop motion-safe:animate-pop-in">
          {items.map((item) => (
            <Fragment key={item.label}>
              {item.separatorBefore ? <Menu.Separator className="-mx-1 my-1 h-px bg-border" /> : null}
              <Menu.Item
                disabled={item.disabled}
                onSelect={item.onSelect}
                className={cn(ITEM, item.tone === "destructive" ? "text-destructive data-[highlighted]:bg-destructive/[0.06]" : "text-foreground data-[highlighted]:bg-subtle data-[highlighted]:text-ink")}
              >
                {item.icon ? <item.icon aria-hidden className={cn("size-3.5 shrink-0", item.tone === "destructive" ? "text-destructive" : "text-muted")} /> : null}
                <span className="flex-1">{item.label}</span>
                {item.shortcut ? <Kbd keys={item.shortcut} className="ml-4" /> : null}
              </Menu.Item>
            </Fragment>
          ))}
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
