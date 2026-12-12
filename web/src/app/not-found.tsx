import Link from "next/link";
import { EmptyState } from "@/components/kit";

export default function NotFound() {
  return (
    <div className="flex min-h-dvh items-center justify-center">
      <EmptyState
        kind="no-data"
        title="Page not found"
        description="This address does not match any console page."
        action={
          <Link href="/catalog" className="text-[13px] font-medium text-accent underline decoration-accent/40 underline-offset-4 hover:decoration-accent">
            Go to the catalog
          </Link>
        }
      />
    </div>
  );
}
