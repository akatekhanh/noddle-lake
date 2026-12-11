import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";

type Props = {
  title: ReactNode;
  icon?: LucideIcon;
  /** Small line above the title, e.g. the parent path. */
  eyebrow?: ReactNode;
  description?: ReactNode;
  /** Compact facts strip (owner, mode...) under the title. */
  facts?: ReactNode;
  actions?: ReactNode;
};

export function PageHeader({ title, icon: Icon, eyebrow, description, facts, actions }: Props) {
  return (
    <header className="flex flex-wrap items-start justify-between gap-3 pb-4">
      <div className="flex min-w-0 items-start gap-2.5">
        {Icon ? (
          <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-md bg-parchment">
            <Icon aria-hidden className="size-4 text-ink" />
          </span>
        ) : null}
        <div className="min-w-0">
          {eyebrow ? <div className="truncate text-xs text-muted">{eyebrow}</div> : null}
          <h1 className="text-lg leading-7 font-semibold break-words text-ink">{title}</h1>
          {description ? <p className="mt-0.5 text-[13px] text-muted">{description}</p> : null}
          {facts ? <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted">{facts}</div> : null}
        </div>
      </div>
      {actions ? <div className="flex flex-wrap items-center gap-2">{actions}</div> : null}
    </header>
  );
}
