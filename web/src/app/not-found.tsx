import Link from "next/link";
import { EmptyState, LakeMark } from "@/components/kit";

export default function NotFound() {
  return (
    <div className="flex min-h-dvh flex-col items-center justify-center gap-6 bg-background px-4">
      <LakeMark className="size-9" />
      <div className="w-full max-w-md rounded-xl border border-border bg-surface shadow-card">
        <EmptyState
          kind="no-matches"
          title="Page not found"
          description="This address does not match any console page."
          action={
            <Link
              href="/"
              className="inline-flex h-7 items-center rounded-md bg-accent px-2.5 text-xs font-medium text-surface hover:bg-accent-strong"
            >
              Go to my console
            </Link>
          }
        />
      </div>
    </div>
  );
}
