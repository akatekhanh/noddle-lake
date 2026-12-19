"use client";

import { Bot, Plus } from "lucide-react";
import { useState } from "react";
import { Select } from "@/components/kit";
import { GatedButton } from "@/components/patterns";
import { useHoldsCheck } from "@/features/permissions/queries";
import type { ModelVersion } from "@/lib/api/types";
import { AgentDefinition } from "./agent-definition";
import { AgentVersionForm } from "./agent-version-form";

/** Agent versions, newest first. */
export function agentVersions(versions: readonly ModelVersion[] | undefined): ModelVersion[] {
  return (versions ?? []).filter((v) => v.kind === "agent").sort((a, b) => b.version - a.version);
}

export const CREATE_VERSION_REASON = (model: string) => `Needs CREATE MODEL VERSION on ${model}.`;

/**
 * The agent part of a model's versions panel: the definition of an agent
 * version (the newest by default) and "New agent version", which starts
 * from the newest definition. Disabled with the reason without CREATE MODEL
 * VERSION on the model.
 */
export function AgentVersionsSection({ model, versions }: { model: string; versions: readonly ModelVersion[] | undefined }) {
  const agents = agentVersions(versions);
  const { holds: canCreate, checking } = useHoldsCheck("registered_model", model, "CREATE MODEL VERSION");
  const [picked, setPicked] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const shown = agents.find((v) => String(v.version) === picked) ?? agents[0];

  return (
    <section aria-label="Agent" className="flex flex-col gap-2 rounded-md border border-border p-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-1.5 text-xs font-semibold text-ink">
          <Bot aria-hidden className="size-3.5 text-muted" />
          Agent
        </h3>
        <div className="flex items-center gap-2">
          {agents.length > 1 ? (
            <Select
              size="sm"
              aria-label="Agent version shown"
              className="w-32"
              value={String(shown?.version ?? "")}
              onValueChange={setPicked}
              options={agents.map((v) => ({ value: String(v.version), label: `Version ${v.version}` }))}
            />
          ) : null}
          <GatedButton allowed={canCreate} checking={checking} reason={CREATE_VERSION_REASON(model)} size="sm" icon={Plus} onClick={() => setCreating(true)}>
            New agent version
          </GatedButton>
        </div>
      </div>
      {shown?.agent ? (
        <>
          <p className="text-xs text-muted">
            Version {shown.version}
            {shown.comment ? ` - ${shown.comment}` : ""}
          </p>
          <AgentDefinition agent={shown.agent} label={`Agent definition of version ${shown.version}`} />
        </>
      ) : (
        <p className="text-xs text-muted">No agent versions. An agent is a version with a system prompt, a chat endpoint, tools and a step limit that the AI gateway runs when an endpoint serves it.</p>
      )}
      <AgentVersionForm model={model} open={creating} onOpenChange={setCreating} from={agents[0]?.agent} onCreated={(v) => setPicked(String(v.version))} />
    </section>
  );
}
