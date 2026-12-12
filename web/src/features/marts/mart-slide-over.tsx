"use client";

import { Play, ShieldCheck } from "lucide-react";
import Link from "next/link";
import { Button, SlideOver } from "@/components/kit";
import { useCatalogHref } from "@/features/catalog/use-catalog-href";
import { formatTimestamp } from "@/lib/format";
import type { Mart } from "@/lib/api/types";
import { CopyState, RefreshMartButton, ServedSnapshot } from "./mart-copy";

type Props = { mart: Mart | null; onClose: () => void; onQuery: (mart: Mart) => void };

function Fact({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div className="grid grid-cols-[9rem_1fr] gap-2 py-1.5 text-[13px]">
      <dt className="text-muted">{label}</dt>
      <dd className="min-w-0 break-words text-ink">{children}</dd>
    </div>
  );
}

/** catalog.schema.table split into its parts (names with dots are not split further). */
function tableParts(fullName: string): [string, string, string] | null {
  const parts = fullName.split(".");
  return parts.length === 3 ? [parts[0]!, parts[1]!, parts[2]!] : null;
}

/**
 * One mart: what it serves and from where, its copy state, and who may
 * query it. A mart has no grants of its own - access follows SELECT on its
 * source table, so Permissions links to that table's grants.
 */
export function MartSlideOver({ mart, onClose, onQuery }: Props) {
  const catalogHref = useCatalogHref();
  const parts = mart ? tableParts(mart.source_table) : null;
  const sourceHref = parts ? catalogHref(...parts) : null;
  return (
    <SlideOver
      open={mart !== null}
      onOpenChange={(open) => !open && onClose()}
      title={mart?.name ?? ""}
      subtitle="Serving mart"
      actions={
        mart ? (
          <>
            <RefreshMartButton mart={mart} />
            <Button size="sm" variant="primary" icon={Play} onClick={() => onQuery(mart)}>
              Query in SQL editor
            </Button>
          </>
        ) : null
      }
    >
      {mart ? (
        <div className="flex flex-col gap-5">
          <section aria-labelledby="mart-serving">
            <h3 id="mart-serving" className="text-[13px] font-semibold text-ink">
              Serving
            </h3>
            <dl className="mt-1 divide-y divide-border">
              <Fact label="Source table">
                {sourceHref ? (
                  <Link href={sourceHref} className="font-mono text-xs underline decoration-border underline-offset-2 hover:decoration-accent">
                    {mart.source_table}
                  </Link>
                ) : (
                  <span className="font-mono text-xs">{mart.source_table}</span>
                )}
              </Fact>
              <Fact label="Queried as">
                <span className="font-mono text-xs">{mart.target_table}</span>
              </Fact>
              <Fact label="Served snapshot">
                <ServedSnapshot mart={mart} />
              </Fact>
              <Fact label="Last copy">
                <CopyState mart={mart} />
              </Fact>
              <Fact label="Refreshed">{formatTimestamp(mart.refreshed_at ?? mart.created_at)}</Fact>
              <Fact label="Created by">{mart.created_by}</Fact>
            </dl>
          </section>
          <section aria-labelledby="mart-permissions" className="rounded-md border border-border bg-subtle p-3">
            <h3 id="mart-permissions" className="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
              <ShieldCheck aria-hidden className="size-4 text-muted" />
              Permissions
            </h3>
            <p className="mt-1 text-[13px] text-foreground">
              A mart has no grants of its own. Who may query it follows <span className="font-mono text-xs">SELECT</span> on its source table, and that
              table&apos;s row filters and column masks apply to every query.
            </p>
            {sourceHref ? (
              <Link href={`${sourceHref}?tab=permissions`} className="mt-2 inline-block text-[13px] font-medium text-accent hover:underline">
                Manage grants on {mart.source_table}
              </Link>
            ) : null}
          </section>
        </div>
      ) : null}
    </SlideOver>
  );
}
