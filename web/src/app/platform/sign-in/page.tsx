import type { Metadata } from "next";
import { nextWithinConsole } from "@/lib/session/console-routing";
import { safeNextPath } from "@/lib/session/request-guards";
import { PlatformSignInForm } from "./platform-sign-in-form";

export const metadata: Metadata = { title: "Platform sign-in" };

type Props = { searchParams: Promise<{ next?: string; expired?: string }> };

export default async function PlatformSignInPage({ searchParams }: Props) {
  const { next, expired } = await searchParams;
  // Only same-origin paths inside the platform console are allowed as the post-sign-in target.
  const target = nextWithinConsole("platform", safeNextPath(next));
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <PlatformSignInForm next={target} expired={expired === "1"} />
    </div>
  );
}
