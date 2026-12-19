import type { ReactNode } from "react";

/** Padded canvas for list and admin pages. Full-bleed areas skip it. */
export function PageBody({ children }: { children: ReactNode }) {
  return <div className="mx-auto w-full max-w-[1400px] px-4 pt-4 pb-8 sm:px-6">{children}</div>;
}
