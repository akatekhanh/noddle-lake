"use client";

import { Play } from "lucide-react";
import type { KeyboardEvent } from "react";
import { Button, Textarea } from "@/components/kit";

type Props = {
  value: string;
  onChange: (value: string) => void;
  onRun: () => void;
  running: boolean;
};

const IS_MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

/** Plain SQL editor: one SELECT over marts; Cmd/Ctrl+Enter runs it. */
export function SqlEditor({ value, onChange, onRun, running }: Props) {
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      if (!running && value.trim() !== "") onRun();
    }
  };
  return (
    <div className="flex flex-col gap-2">
      <label htmlFor="sql-editor" className="sr-only">
        SQL
      </label>
      <Textarea
        id="sql-editor"
        mono
        rows={8}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        placeholder="SELECT * FROM my_mart LIMIT 100"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
        className="min-h-40 resize-y"
      />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-muted">
          One SELECT over this workspace&apos;s marts, read-only. Row filters and column masks apply.{" "}
          <kbd className="rounded border border-parchment px-1 font-mono text-[11px]">{IS_MAC ? "Cmd" : "Ctrl"}+Enter</kbd> runs it.
        </p>
        <Button variant="primary" icon={Play} loading={running} disabled={value.trim() === ""} onClick={onRun}>
          Run
        </Button>
      </div>
    </div>
  );
}
