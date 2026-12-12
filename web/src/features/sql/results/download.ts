// Client-side downloads of a result already in the browser: the rows never
// go back to a server (they are data-plane content, data_paths).

/** File name for an export: `query-<yyyymmdd-hhmmss>.<ext>` in local time. */
export function exportFileName(extension: "csv" | "json", now = new Date()): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  return `query-${stamp}.${extension}`;
}

/** Saves `text` as a file through a temporary object URL. */
export function downloadText(fileName: string, mime: string, text: string): void {
  // A BOM lets spreadsheet apps read UTF-8 CSV correctly.
  const parts = mime.startsWith("text/csv") ? ["﻿", text] : [text];
  const url = URL.createObjectURL(new Blob(parts, { type: mime }));
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  link.rel = "noopener";
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}
