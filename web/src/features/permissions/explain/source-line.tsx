"use client";

import Link from "next/link";
import type { ReactNode } from "react";
import { Chip } from "@/components/kit";
import { ObjectIcon, securableIconKind } from "@/components/patterns";
import type { PrivilegeSource } from "@/lib/api/types";
import { useSecurableHref } from "./use-securable-href";

const KIND_LABEL: Record<PrivilegeSource["kind"], string> = {
  DIRECT: "direct",
  GROUP: "group",
  INHERITED: "inherited",
  OWNERSHIP: "ownership",
  METASTORE_ADMIN: "metastore admin",
};

function Where({ source }: { source: PrivilegeSource }) {
  const href = useSecurableHref()(source.securable_type, source.full_name);
  const kind = securableIconKind(source.securable_type);
  const name = (
    <span className="inline-flex items-baseline gap-1">
      {kind ? <ObjectIcon kind={kind} className="self-center" /> : null}
      <span className="font-mono text-xs">{source.full_name}</span>
    </span>
  );
  return (
    <>
      {source.securable_type}{" "}
      {href ? (
        <Link href={href} className="underline decoration-border underline-offset-2 hover:decoration-accent">
          {name}
        </Link>
      ) : (
        name
      )}
    </>
  );
}

function describe(source: PrivilegeSource, where: ReactNode): ReactNode {
  const granted = source.granted ? <span className="font-medium text-ink">{source.granted}</span> : "it";
  const group = source.group ? (
    <>
      {" "}
      through group <span className="font-medium text-ink">{source.group}</span>
    </>
  ) : null;
  switch (source.kind) {
    case "DIRECT":
      return <>Granted {granted} on this securable.</>;
    case "GROUP":
      return <>Granted {granted} on this securable{group}.</>;
    case "INHERITED":
      return (
        <>
          Granted {granted} on {where}
          {group}; grants on a container apply to everything inside it.
        </>
      );
    case "OWNERSHIP":
      return (
        <>
          Owns {where}
          {group}.
        </>
      );
    case "METASTORE_ADMIN":
      return <>Metastore admin of {where}.</>;
  }
}

/** One reason a principal holds a privilege (getEffectivePermissions source). */
export function SourceLine({ source }: { source: PrivilegeSource }) {
  return (
    <li className="flex flex-wrap items-baseline gap-1.5 text-xs text-foreground">
      <Chip tone={source.kind === "INHERITED" || source.kind === "GROUP" ? "outline" : "neutral"}>{KIND_LABEL[source.kind]}</Chip>
      <span className="min-w-0 break-words">{describe(source, <Where source={source} />)}</span>
    </li>
  );
}
