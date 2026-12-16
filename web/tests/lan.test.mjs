import assert from "node:assert/strict"
import http from "node:http"
import { once } from "node:events"
import { test } from "node:test"
import { startLanGateway } from "../scripts/lan.mjs"

const get = (port, headers) => new Promise((resolve, reject) => {
  http.get({ host: "127.0.0.1", port, headers }, async response => {
    let body = ""
    for await (const chunk of response) body += chunk
    resolve({ status: response.statusCode, body })
  }).on("error", reject)
})

test("LAN gateway rejects foreign hosts and keeps foreign origins foreign", async () => {
  const upstream = http.createServer((request, response) => response.end(JSON.stringify(request.headers))).listen(0, "127.0.0.1")
  await once(upstream, "listening")
  const upstreamPort = upstream.address().port
  const gateway = startLanGateway({ host: "127.0.0.1", port: 0, upstreamPort })
  await once(gateway, "listening")
  const { port } = gateway.address()
  try {
    for (const host of ["evil.test", "10.9.9.9", "2130706433"]) assert.equal((await get(port, { host })).status, 403)
    for (const host of [`127.0.0.1:${port}`, "mac-mini:3001", "mac-mini.local:3001", "mac-mini.tail1.ts.net:3001"]) {
      const own = await get(port, { host, origin: `http://${host}` })
      assert.equal(own.status, 200)
      assert.equal(JSON.parse(own.body).origin, `http://127.0.0.1:${upstreamPort}`)
    }
    const foreign = await get(port, { host: `127.0.0.1:${port}`, origin: "http://evil.test" })
    assert.equal(JSON.parse(foreign.body).origin, "http://evil.test")
  } finally {
    gateway.closeAllConnections(); gateway.close()
    upstream.closeAllConnections(); upstream.close()
  }
})
