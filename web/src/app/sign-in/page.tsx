import type { Metadata } from "next";
import { safeNextPath } from "@/lib/session/request-guards";
import { SignInForm } from "./sign-in-form";

export const metadata: Metadata = { title: "Development sign-in" };

type Props = { searchParams: Promise<{ next?: string; expired?: string }> };

export default async function SignInPage({ searchParams }: Props) {
  const { next, expired } = await searchParams;
  // Only same-origin paths are allowed as the post-sign-in target.
  const target = safeNextPath(next);
  return (
    <div className="flex min-h-dvh items-center justify-center px-4 py-10">
      <SignInForm next={target} expired={expired === "1"} />
    </div>
  );
}
