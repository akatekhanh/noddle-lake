"use client";

import { useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type Ref } from "react";
import type { YamlEditorInstance, YamlProblem } from "./create-yaml-editor";

export type YamlEditorHandle = { revealLine: (line: number) => void };

type Props = {
  value: string;
  onChange: (value: string) => void;
  /** Accessible name of the editing area. */
  label: string;
  readOnly?: boolean;
  problems?: YamlProblem[];
  describedBy?: string;
  editorRef?: Ref<YamlEditorHandle>;
};

const NO_PROBLEMS: YamlProblem[] = [];

/**
 * A YAML text editor on CodeMirror, loaded as its own chunk; until it is in,
 * the text shows as a static block. Problems are marked on their lines.
 */
export function YamlEditor({ value, onChange, label, readOnly = false, problems = NO_PROBLEMS, describedBy, editorRef }: Props) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<YamlEditorInstance | null>(null);
  const [loaded, setLoaded] = useState(false);
  const latest = useRef({ value, onChange, readOnly, label, describedBy });
  useLayoutEffect(() => {
    latest.current = { value, onChange, readOnly, label, describedBy };
  });

  useEffect(() => {
    let cancelled = false;
    let created: YamlEditorInstance | null = null;
    void import("./create-yaml-editor").then(({ createYamlEditor }) => {
      if (cancelled || !host.current) return;
      const now = latest.current;
      created = createYamlEditor(host.current, {
        doc: now.value,
        label: now.label,
        readOnly: now.readOnly,
        describedBy: now.describedBy,
        onDoc: (text) => latest.current.onChange(text),
      });
      editor.current = created;
      setLoaded(true);
    });
    return () => {
      cancelled = true;
      created?.destroy();
      editor.current = null;
    };
  }, []);

  useEffect(() => editor.current?.setDoc(value), [value, loaded]);
  useEffect(() => editor.current?.setReadOnly(readOnly), [readOnly, loaded]);
  useEffect(() => editor.current?.setProblems(problems), [problems, loaded, value]);

  useImperativeHandle(editorRef, () => ({ revealLine: (line) => editor.current?.revealLine(line) }), []);

  return (
    <div className="relative min-w-0">
      <div ref={host} className="min-w-0" />
      {loaded ? null : (
        <pre aria-hidden className="m-0 min-h-40 overflow-hidden rounded-md border border-border bg-surface py-2 pr-2 pl-12 font-mono text-[13px] leading-5 whitespace-pre text-muted">
          {value}
        </pre>
      )}
    </div>
  );
}
