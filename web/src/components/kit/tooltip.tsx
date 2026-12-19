"use client";

import * as RadixTooltip from "@radix-ui/react-tooltip";
import { createContext, useContext, type ReactElement, type ReactNode } from "react";

const InProvider = createContext(false);

// Tooltips open on focus only when the focus came from the Tab key. Focus
// that a dialog or panel moves on open (after a click or Enter) would
// otherwise pop a tooltip that also swallows the first Escape.
let tabbing = false;
if (typeof window !== "undefined") {
  window.addEventListener("keydown", (event) => void (tabbing = event.key === "Tab"), true);
  window.addEventListener("pointerdown", () => void (tabbing = false), true);
}

/**
 * Mount once around a console (ConsoleFrame and the root Providers do), so
 * moving between tooltips skips the open delay. Tooltips outside one get
 * their own provider.
 */
export function TooltipProvider({ children, delay = 300 }: { children: ReactNode; delay?: number }) {
  return (
    <RadixTooltip.Provider delayDuration={delay} skipDelayDuration={200}>
      <InProvider.Provider value={true}>{children}</InProvider.Provider>
    </RadixTooltip.Provider>
  );
}

type Props = {
  /** Short text; nothing renders around the trigger when empty. */
  content: ReactNode;
  /** One focusable element (a button or link); it receives the trigger props. */
  children: ReactElement;
  side?: "top" | "right" | "bottom" | "left";
  align?: "start" | "center" | "end";
  /** Optional shortcut hint shown after the text, e.g. <Kbd keys={["Mod", "K"]} />. */
  shortcut?: ReactNode;
};

/** Hover and focus hint for icon-only controls and truncated values. Never the only place a fact lives. */
export function Tooltip({ content, children, side = "top", align = "center", shortcut }: Props) {
  const hasProvider = useContext(InProvider);
  if (content === null || content === undefined || content === "") return children;
  const tip = (
    <RadixTooltip.Root>
      <RadixTooltip.Trigger
        asChild
        onFocus={(event) => {
          if (!tabbing) event.preventDefault();
        }}
      >
        {children}
      </RadixTooltip.Trigger>
      <RadixTooltip.Portal>
        <RadixTooltip.Content
          side={side}
          align={align}
          sideOffset={6}
          collisionPadding={8}
          className="z-[70] flex max-w-xs items-center gap-2 rounded-md bg-ink px-2 py-1 text-xs leading-4 font-medium text-surface shadow-pop motion-safe:animate-fade-in"
        >
          <span className="min-w-0 break-words">{content}</span>
          {shortcut ? <span className="shrink-0 opacity-80">{shortcut}</span> : null}
          <RadixTooltip.Arrow width={9} height={4} className="fill-ink" />
        </RadixTooltip.Content>
      </RadixTooltip.Portal>
    </RadixTooltip.Root>
  );
  return hasProvider ? tip : <TooltipProvider>{tip}</TooltipProvider>;
}
