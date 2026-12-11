// In-memory stand-in for next/navigation in component tests. It keeps the
// URL in sync with window.location so useUrlState reads the same thing, and
// records every navigation with its history mode.
import { useMemo, useSyncExternalStore } from "react";

const ORIGIN = "http://localhost:3000";
let current = new URL("/", ORIGIN);
let params: Record<string, string> = {};
const listeners = new Set<() => void>();

export const navigations: { href: string; mode: "push" | "replace" }[] = [];

function emit() {
  for (const listener of listeners) listener();
}

function go(href: string, mode: "push" | "replace") {
  current = new URL(href, current);
  window.history[mode === "push" ? "pushState" : "replaceState"](null, "", `${current.pathname}${current.search}`);
  navigations.push({ href: `${current.pathname}${current.search}`, mode });
  emit();
}

export function setTestUrl(href: string, routeParams: Record<string, string> = {}) {
  current = new URL(href, ORIGIN);
  params = routeParams;
  window.history.replaceState(null, "", `${current.pathname}${current.search}`);
  navigations.length = 0;
  emit();
}

export function currentUrl(): URL {
  return new URL(current.href);
}

const router = {
  push: (href: string) => go(href, "push"),
  replace: (href: string) => go(href, "replace"),
  back: () => undefined,
  forward: () => undefined,
  refresh: () => undefined,
  prefetch: () => undefined,
};

function useHref() {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current.href,
    () => current.href,
  );
}

export function useRouter() {
  return router;
}

export function usePathname() {
  return new URL(useHref()).pathname;
}

export function useSearchParams() {
  const href = useHref();
  return useMemo(() => new URL(href).searchParams, [href]);
}

export function useParams() {
  return params;
}

export function redirect(href: string): never {
  throw new Error(`redirect(${href})`);
}

export function notFound(): never {
  throw new Error("notFound()");
}

export const testRouter = { go };
