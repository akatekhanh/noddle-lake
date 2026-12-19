"use client";

import { useEffect, useState } from "react";

/**
 * The current time, refreshed every `intervalMs` (default 30 s), so
 * relative times ("3 min ago") stay right on a page left open.
 */
export function useNow(intervalMs = 30_000): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(timer);
  }, [intervalMs]);
  return now;
}
