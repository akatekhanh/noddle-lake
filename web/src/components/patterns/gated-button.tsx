"use client";

import { useId, type ComponentProps } from "react";
import { Button } from "@/components/kit";
import { Hint } from "./hint";

/** What a gated action says while the caller's access is still being checked. */
export const CHECKING_ACCESS = "Checking your access...";

type Props = ComponentProps<typeof Button> & {
  /** Whether the caller may do this. Ignored while `checking`. */
  allowed: boolean;
  /** Shown when not allowed: name the missing privilege, e.g. "Needs CAN_MANAGE on this compute." */
  reason: string;
  /**
   * The caller's access is not known yet (effective permissions, the
   * workspace's products... still loading): the button is disabled and says
   * so, without claiming a denial, then settles on `allowed`.
   */
  checking?: boolean;
};

/**
 * A button the caller may lack the privilege for: shown disabled with a
 * tooltip that names the missing privilege, rather than hidden. While the
 * access is being checked it is disabled too, never briefly enabled. The
 * wrapper takes focus so keyboard users reach the tooltip too.
 */
export function GatedButton({ allowed, reason, checking = false, disabled, ...rest }: Props) {
  const id = useId();
  if (allowed && !checking) return <Button disabled={disabled} {...rest} />;
  const label = checking ? CHECKING_ACCESS : reason;
  return (
    <Hint label={label}>
      <span tabIndex={0} data-gated={checking ? "checking" : "denied"} aria-busy={checking || undefined} className="inline-flex rounded-md">
        <Button {...rest} disabled aria-describedby={id} />
        <span id={id} className="sr-only">
          {label}
        </span>
      </span>
    </Hint>
  );
}
