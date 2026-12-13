import { NextRequest, NextResponse } from "next/server"

const protectedPaths = ["/onboarding", "/dashboard", "/projects", "/struggles", "/evidence", "/settings", "/admin", "/disputes", "/program-review", "/cli/pair"]

export function proxy(request: NextRequest) {
  const isLocalPreview = process.env.NODE_ENV === "development" && (process.env.HACKAI_DEMO_MODE === "1" || Boolean(process.env.HACKAI_DEV_API_TOKEN))
    && (request.nextUrl.hostname === "127.0.0.1" || request.nextUrl.hostname === "localhost")

  const needsSession = protectedPaths.some(
    (path) => request.nextUrl.pathname === path || request.nextUrl.pathname.startsWith(`${path}/`),
  )

  const session =
    request.cookies.get("__Host-hackai_session")?.value ??
    request.cookies.get("hackai_session")?.value
  // The browser cannot validate a signed session token. Treat the cookie as an
  // opaque credential and let the API verify its signature and expiry.
  if (needsSession && !session && !isLocalPreview) {
    const destination = new URL("/login", request.url)
    destination.searchParams.set("and", `${request.nextUrl.pathname}${request.nextUrl.search}`)
    return NextResponse.redirect(destination)
  }

  return NextResponse.next()
}

export const config = {
  matcher: ["/onboarding/:path*", "/dashboard/:path*", "/projects/:path*", "/struggles/:path*", "/evidence/:path*", "/settings/:path*", "/admin/:path*", "/disputes/:path*", "/program-review/:path*", "/cli/pair/:path*"],
}
