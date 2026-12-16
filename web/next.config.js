/** @type {import('next').NextConfig} */
// Rewrites run inside the Next server. They must target the private API
// origin, never the public site URL, otherwise /api requests recurse through
// the edge proxy.
const apiUrl = process.env.INTERNAL_API_URL || "http://127.0.0.1:3000"
const hasLocalDevApiToken = process.env.NODE_ENV === "development" && Boolean(process.env.HACKAI_DEV_API_TOKEN)

const nextConfig = {
  reactStrictMode: true,
  // Stops `next dev` from writing upgrade instructions for coding agents into AGENTS.md.
  experimental: { agentUpgrade: false },
  output: "standalone",
  // Keep release builds isolated from a running `next dev` server. The deploy
  // script uses `.next-deploy`; local development continues using `.next`.
  distDir: process.env.HACKAI_NEXT_DIST_DIR || ".next",
  typescript: {
    tsconfigPath: process.env.HACKAI_NEXT_TSCONFIG || "tsconfig.json",
  },
  outputFileTracingRoot: __dirname,
  webpack(config) {
    // A parent package-lock may otherwise make Next choose the wrong project
    // root, which breaks the `@/` alias in standalone production builds.
    config.resolve.alias["@"] = __dirname
    return config
  },
  async redirects() {
    return [
      { source: "/sessions", destination: "/struggles", permanent: true },
      { source: "/sessions/:path*", destination: "/struggles/:path*", permanent: true },
    ]
  },
  async rewrites() {
    return [
      { source: "/auth/:path*", destination: `${apiUrl}/auth/:path*` },
      { source: "/callback", destination: `${apiUrl}/callback` },
      { source: "/healthz", destination: `${apiUrl}/healthz` },
      { source: "/.well-known/trackertracker.json", destination: `${apiUrl}/api/v1/public/trackertracker` },
      ...(!hasLocalDevApiToken ? [{ source: "/api/:path*", destination: `${apiUrl}/api/:path*` }] : []),
    ]
  },
}

module.exports = nextConfig
