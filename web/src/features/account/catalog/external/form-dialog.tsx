"use client";

import type { ReactNode } from "react";
import { Button, Dialog, ErrorBanner } from "@/components/kit";

type Props = {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  description: ReactNode;
  pending: boolean;
  error: unknown;
  dirty: boolean;
  submitLabel?: string;
  onSubmit: () => void;
  children: ReactNode;
};

/** Create dialog shell shared by the external data forms: Enter submits, errors inline. */
export function FormDialog({ open, onOpenChange, title, description, pending, error, dirty, submitLabel = "Create", onSubmit, children }: Props) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={title}
      description={description}
      dismissible={!dirty}
      footer={
        <>
          <Button onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button variant="primary" loading={pending} onClick={onSubmit}>
            {submitLabel}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault();
          onSubmit();
        }}
      >
        {children}
        {error ? <ErrorBanner error={error} /> : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

/** A labelled checkbox in the kit's compact style. */
export function CheckboxField({ id, label, hint, checked, onChange }: { id: string; label: string; hint?: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <label htmlFor={id} className="flex items-start gap-2 text-[13px] text-foreground">
      <input id={id} type="checkbox" className="mt-0.5 accent-accent" checked={checked} onChange={(event) => onChange(event.target.checked)} />
      <span>
        {label}
        {hint ? <span className="block text-xs text-muted">{hint}</span> : null}
      </span>
    </label>
  );
}

export const SECURABLE_NAME = /^[A-Za-z_][A-Za-z0-9_-]*$/;
export const NAME_ERROR = "Enter a name: letters, digits, _ and -.";
