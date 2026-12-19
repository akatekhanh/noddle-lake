import type { Metadata, Viewport } from "next";
import type { ReactNode } from "react";
import "./globals.css";
import { Providers } from "./providers";

export const metadata: Metadata = {
  title: { default: "Noddle Lake", template: "%s - Noddle Lake" },
  description: "Noddle Lake console",
};

// The palette has light tokens only (architecture.yaml ui.palette); keep form
// controls and scrollbars light until a dark theme is added there.
export const viewport: Viewport = { colorScheme: "light" };

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="en">
      <body>
        <Providers>{children}</Providers>
      </body>
    </html>
  );
}
