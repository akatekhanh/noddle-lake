"use client";

import { useCallback, useSyncExternalStore } from "react";

// A string UI preference kept in localStorage (e.g. the selected product of
// a workspace). Server render and first paint read null; storage errors are
// ignored, so the preference simply does not persist then.
const EVENT = "lake:preference";

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function usePersistentValue(key: string): [string | null, (value: string) => void] {
  const subscribe = useCallback((onChange: () => void) => {
    window.addEventListener(EVENT, onChange);
    window.addEventListener("storage", onChange);
    return () => {
      window.removeEventListener(EVENT, onChange);
      window.removeEventListener("storage", onChange);
    };
  }, []);
  const value = useSyncExternalStore(subscribe, () => read(key), () => null);
  const set = useCallback(
    (next: string) => {
      try {
        window.localStorage.setItem(key, next);
      } catch {
        // Private mode or blocked storage.
      }
      window.dispatchEvent(new Event(EVENT));
    },
    [key],
  );
  return [value, set];
}
