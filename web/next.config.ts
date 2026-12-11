import type { NextConfig } from "next";

// ADR-012: Node server built with output "standalone". The /api/* rewrite to
// the metastore lives in src/proxy.ts because it must attach the dev token
// from the HttpOnly cookie at request time.
const nextConfig: NextConfig = {
  output: "standalone",
  reactStrictMode: true,
  poweredByHeader: false,
  devIndicators: false,
};

export default nextConfig;
