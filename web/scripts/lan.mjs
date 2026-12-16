import http from "node:http"
import net from "node:net"
import { networkInterfaces } from "node:os"

/**
 * Open LAN/Tailscale entrance to the loopback-only dev server. There is no
 * login by the owner's choice: anyone who can reach this port acts as the saved
 * HackAI account. The Host check stops websites from getting in through DNS
 * rebinding, so do not remove it.
 */
export function startLanGateway({ host, port, upstreamPort }) {
  const allowed = request => {
    const name = (request.headers.host ?? "").replace(/:\d+$/, "").toLowerCase()
    return name === host || /^[a-z0-9-]*[a-z][a-z0-9-]*$|\.local$|\.ts\.net$/.test(name)
  }
  const upstream = `127.0.0.1:${upstreamPort}`
  const forwardHeaders = request => {
    const headers = { ...request.headers, host: upstream }
    // Only same-origin requests are translated; foreign origins stay foreign
    // so the API proxy's cross-origin check still rejects them.
    if (headers.origin === `http://${request.headers.host}`) headers.origin = `http://${upstream}`
    return headers
  }

  const server = http.createServer((request, response) => {
    if (!allowed(request)) {
      response.writeHead(403).end("Unknown host")
      return
    }
    const forwarded = http.request({ host: "127.0.0.1", port: upstreamPort, method: request.method, path: request.url, headers: forwardHeaders(request) }, result => {
      const headers = { ...result.headers }
      if (headers.location) headers.location = headers.location.replace(/^http:\/\/(127\.0\.0\.1|localhost):\d+/, "")
      response.writeHead(result.statusCode ?? 502, headers)
      result.pipe(response)
    })
    forwarded.on("error", () => { if (!response.headersSent) response.writeHead(502); response.end() })
    response.on("close", () => forwarded.destroy())
    request.pipe(forwarded)
  })

  // Hot reload uses a WebSocket.
  server.on("upgrade", (request, socket, head) => {
    socket.on("error", () => socket.destroy())
    if (!allowed(request)) { socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n"); return }
    const forwarded = net.connect(upstreamPort, "127.0.0.1", () => {
      const lines = Object.entries(forwardHeaders(request)).map(([name, value]) => `${name}: ${value}`)
      forwarded.write(`GET ${request.url} HTTP/1.1\r\n${lines.join("\r\n")}\r\n\r\n`)
      if (head.length) forwarded.write(head)
      socket.pipe(forwarded).pipe(socket)
    })
    forwarded.on("error", () => socket.destroy())
    socket.on("close", () => forwarded.destroy())
  })
  return server.listen(port, host)
}

if (import.meta.main) {
  // Covers Wi-Fi/Ethernet and VPN interfaces such as Tailscale.
  const addresses = Object.values(networkInterfaces()).flat().filter(entry => entry?.family === "IPv4" && !entry.internal)
  for (const { address } of addresses) {
    startLanGateway({ host: address, port: 3001, upstreamPort: 3001 })
      .on("listening", () => console.log(`LAN: http://${address}:3001`))
      .on("error", error => console.warn(`LAN access unavailable on ${address}: ${error.message}`))
  }
}
