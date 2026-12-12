import type { NextConfig } from "next";

// Host names besides localhost that may load the dev server's assets
// (LAKE_WEB_DEV_ALLOWED_HOSTS, comma-separated, passed by dev/up.sh). Next.js
// refuses other hosts in development; production builds ignore this.
// With one host per console (LAKE_WEB_DOMAIN, architecture.yaml#web_app.hosts)
// every host under that domain may too; Next allows **.localhost already.
const webDomain = (process.env.LAKE_WEB_DOMAIN ?? "").trim().toLowerCase();
const allowedDevOrigins = [...(process.env.LAKE_WEB_DEV_ALLOWED_HOSTS ?? "").split(","), webDomain ? `**.${webDomain}` : ""]
  .map((host) => host.trim())
  .filter(Boolean);

// ADR-012: Node server built with output "standalone". The /api/* rewrite to
// the metastore lives in src/proxy.ts because it must attach the dev token
// from the HttpOnly cookie at request time.
const nextConfig: NextConfig = {
  output: "standalone",
  reactStrictMode: true,
  poweredByHeader: false,
  devIndicators: false,
  allowedDevOrigins,
};

export default nextConfig;
