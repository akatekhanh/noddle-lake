import { contract } from "@/generated/contract";

/** The policy expression language, straight from business-spec policies. */
export function ExpressionHint({ kind }: { kind: "row-filter" | "mask" }) {
  return (
    <div className="rounded-md border border-parchment px-3 py-2.5 text-xs text-foreground">
      <p className="mb-1 font-semibold text-ink">Expression language</p>
      <ul className="flex list-disc flex-col gap-1 pl-4">
        {contract.policies.expressionLanguage.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
      <p className="mt-2 text-muted">
        Example:{" "}
        <code className="text-ink">
          {kind === "row-filter"
            ? "is_account_group_member('auditors') OR region = 'eu'"
            : "CASE WHEN is_account_group_member('hr') THEN salary ELSE NULL END"}
        </code>
      </p>
    </div>
  );
}
