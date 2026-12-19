import type { ReactNode } from "react";

type Props = {
  /** id of the control; the error is rendered as `${id}-error` for aria-describedby. */
  id: string;
  label: string;
  hint?: ReactNode;
  error?: string | null;
  /** Marks the label as required (the control still needs `required`). */
  required?: boolean;
  /** Muted "Optional" after the label. */
  optional?: boolean;
  /** Control at the right end of the label row (e.g. "Generate"). */
  labelAction?: ReactNode;
  children: ReactNode;
};

/** Label, control, hint and inline error, stacked. */
export function Field({ id, label, hint, error, required = false, optional = false, labelAction, children }: Props) {
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-center justify-between gap-2">
        <label htmlFor={id} className="text-xs font-medium text-foreground">
          {label}
          {required ? (
            <span aria-hidden className="ml-0.5 text-muted">
              *
            </span>
          ) : null}
          {optional ? <span className="ml-1 font-normal text-muted">Optional</span> : null}
        </label>
        {labelAction}
      </div>
      {children}
      {error ? (
        <p id={`${id}-error`} role="alert" className="text-xs text-destructive">
          {error}
        </p>
      ) : hint ? (
        <p id={`${id}-hint`} className="text-xs text-muted">
          {hint}
        </p>
      ) : null}
    </div>
  );
}
