import { NextRequest } from "next/server"

const apiBase = process.env.INTERNAL_API_URL || "http://127.0.0.1:3000"
const maxBodyBytes = 5 * 1024 * 1024

async function proxy(request: NextRequest, context: { params: Promise<{ path: string[] }> }) {
  const token = process.env.HACKAI_DEV_API_TOKEN
  // Read the Host header: nextUrl rewrites 127.0.0.1 to localhost, which never matches the Origin.
  const host = request.headers.get("host") ?? ""
  if (process.env.NODE_ENV !== "development" || !token || !/^(localhost|127\.0\.0\.1)(:\d+)?$/.test(host)) {
    return Response.json({ error: "Not found" }, { status: 404 })
  }

  const { path } = await context.params
  if (request.method !== "GET" && request.method !== "HEAD"
    && request.headers.get("origin") !== `http://${host}`) {
    return Response.json({ error: "Cross-origin requests are not allowed." }, { status: 403 })
  }
  const suffix = path.map(segment => encodeURIComponent(segment)).join("/")
  const upstreamUrl = new URL(`/api/${suffix}${request.nextUrl.search}`, apiBase)
  const headers = new Headers({ Authorization: `Bearer ${token}` })
  const contentType = request.headers.get("content-type")
  const accept = request.headers.get("accept")
  if (contentType) headers.set("content-type", contentType)
  if (accept) headers.set("accept", accept)

  let body: ArrayBuffer | undefined
  if (!new Set(["GET", "HEAD"]).has(request.method)) {
    body = await request.arrayBuffer()
    if (body.byteLength > maxBodyBytes) return Response.json({ error: "Request too large" }, { status: 413 })
  }

  try {
    const upstream = await fetch(upstreamUrl, { method: request.method, headers, body, cache: "no-store", signal: request.signal })
    const responseHeaders = new Headers(upstream.headers)
    for (const name of ["connection", "content-encoding", "content-length", "keep-alive", "transfer-encoding", "upgrade"]) {
      responseHeaders.delete(name)
    }
    responseHeaders.set("cache-control", "no-store")
    return new Response(upstream.body, { status: upstream.status, headers: responseHeaders })
  } catch {
    return Response.json({ error: "The production API could not be reached." }, { status: 502 })
  }
}

export const GET = proxy
export const HEAD = proxy
export const POST = proxy
export const PUT = proxy
export const PATCH = proxy
export const DELETE = proxy
