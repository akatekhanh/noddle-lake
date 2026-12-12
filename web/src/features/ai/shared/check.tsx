import type { ReactNode } from "react";

type Props = { id: string; label: string; checked: boolean; onChange: (checked: boolean) => void; hint?: ReactNode; disabled?: boolean };

/** A checkbox with its label and an optional hint line, in the kit's ink accent. */
export function Check({ id, label, checked, onChange, hint, disabled }: Props) {
  return (
    <div className="flex flex-col gap-0.5">
      <label htmlFor={id} className="flex items-center gap-1.5 text-[13px] text-foreground">
        <input id={id} type="checkbox" className="accent-accent" checked={checked} disabled={disabled} onChange={(event) => onChange(event.target.checked)} />
        {label}
      </label>
      {hint ? <p className="pl-5 text-xs text-muted">{hint}</p> : null}
    </div>
  );
}
