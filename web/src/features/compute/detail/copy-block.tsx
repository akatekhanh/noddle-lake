"use client";

import { Check, Copy } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/kit";

type Props = { label: string; text: string; /** Shown above the block, e.g. the file to paste it into. */ caption?: string };

/** A monospace block to paste somewhere else, with a copy button. */
export function CopyBlock({ label, text, caption }: Props) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  return (
    <section aria-label={label} className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between gap-2">
        <div className="min-w-0">
          <h3 className="text-xs font-semibold text-ink">{label}</h3>
          {caption ? <p className="text-xs text-muted">{caption}</p> : null}
        </div>
        <Button size="sm" variant="ghost" icon={copied ? Check : Copy} aria-label={`Copy ${label}`} onClick={() => void copy()}>
          {copied ? "Copied" : "Copy"}
        </Button>
      </div>
      <div className="overflow-x-auto rounded-md border border-border bg-subtle">
        <pre className="p-3 font-mono text-xs leading-5 text-ink">{text}</pre>
      </div>
    </section>
  );
}

/** One copyable value on a line: principal, client id, URLs. */
export function CopyValue({ label, value }: { label: string; value: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(value);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  };
  return (
    <div className="contents">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className="flex min-w-0 items-center gap-1">
        <span className="min-w-0 font-mono text-xs break-all text-foreground">{value}</span>
        <Button size="sm" variant="ghost" iconOnly icon={copied ? Check : Copy} aria-label={`Copy ${label}`} onClick={() => void copy()} />
      </dd>
    </div>
  );
}
