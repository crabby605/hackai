import { spawn } from "node:child_process"
import { lstat, readFile } from "node:fs/promises"
import { homedir } from "node:os"
import { join } from "node:path"

const configPath = join(homedir(), ".hackai.cfg")
const stat = await lstat(configPath).catch(() => null)
if (!stat?.isFile() || stat.isSymbolicLink() || stat.nlink !== 1 || stat.size > 8_192
  || (typeof process.getuid === "function" && stat.uid !== process.getuid()) || (stat.mode & 0o077) !== 0) {
  throw new Error("Local dev needs a regular ~/.hackai.cfg account config (max 8 KiB).")
}

const config = await readFile(configPath, "utf8")
const values = new Map(config.split(/\r?\n/).map(line => {
  const split = line.indexOf("=")
  return split < 0 ? ["", ""] : [line.slice(0, split).trim(), line.slice(split + 1).trim()]
}))
const token = values.get("api_key")
const target = process.env.INTERNAL_API_URL
const savedServer = values.get("server_url")
if (!token || !target || !savedServer) {
  throw new Error("Local dev needs a HackAI account key and INTERNAL_API_URL.")
}
const targetUrl = new URL(target)
const savedUrl = new URL(savedServer)
if (targetUrl.protocol !== "https:" || targetUrl.origin !== savedUrl.origin) {
  throw new Error("The saved HackAI key is not for the configured HTTPS API host.")
}
if (token.length > 8_192 || /\s/.test(token)) throw new Error("The saved API key has an invalid format.")

process.env.HACKAI_DEV_API_TOKEN = token
process.env.NODE_ENV = "development"
const child = spawn(process.execPath, ["run", "next", "dev", "--webpack", "-p", "3001", "--hostname", "127.0.0.1"], {
  cwd: new URL("..", import.meta.url),
  env: process.env,
  stdio: "inherit",
})

// Node, not Bun: Bun's node:http never completes the hot-reload WebSocket upgrade.
const lan = spawn("node", ["scripts/lan.mjs"], {
  cwd: new URL("..", import.meta.url),
  env: { PATH: process.env.PATH },
  stdio: "inherit",
})
lan.on("error", error => console.warn(`LAN access unavailable: ${error.message}`))

child.on("exit", code => { lan.kill(); process.exitCode = code ?? 1 })
process.on("SIGINT", () => child.kill("SIGINT"))
process.on("SIGTERM", () => child.kill("SIGTERM"))
