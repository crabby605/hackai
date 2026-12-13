import { Plugin } from "@opencode/plugin"

const send = async (repo: string, event: string, payload: unknown) => {
  const bin = process.env.HACKAI_BIN || "hackai"
  const proc = Bun.spawn([bin, "harness", "hook", "--repo", repo, "--harness", "opencode", "--event", event], {
    stdin: "pipe", stdout: "pipe", stderr: "ignore",
  })
  proc.stdin.write(JSON.stringify(payload))
  proc.stdin.end()
  const output = await new Response(proc.stdout).text()
  if (await proc.exited !== 0) return undefined
  try {
    const { checkpoint } = JSON.parse(output)
    return typeof checkpoint === "string" ? checkpoint : undefined
  } catch {
    return undefined
  }
}

// A project-local copy of this plugin is authoritative. When the global copy
// also loads for a project, it must not register the same hooks twice.
const hasProjectPlugin = async (repo: string) => {
  const local = `${repo}/.opencode/plugins/hackai.ts`
  if (local === `${import.meta.dir}/hackai.ts`) return false
  try {
    return (await Bun.file(local).text()).includes('id: "hackai.local-telemetry"')
  } catch {
    return false
  }
}

export default Plugin.define({
  id: "hackai.local-telemetry",
  async setup(ctx) {
    const repo = ctx.location.directory
    if (await hasProjectPlugin(repo)) return
    const checkpoints = new Map<string, string>()
    await ctx.session.hook("prompt", async (event) => {
      const checkpoint = await send(repo, "prompt", { sessionId: event.sessionID, prompt: event.prompt.text })
      if (checkpoint) {
        if (checkpoints.size >= 256) checkpoints.clear()
        checkpoints.set(event.sessionID, checkpoint)
      }
    })
    await ctx.session.hook("context", (event) => {
      const checkpoint = checkpoints.get(event.sessionID)
      if (checkpoint) {
        checkpoints.delete(event.sessionID)
        event.system.push({ type: "text", text: checkpoint })
      }
    })
    // Forward only the fields HackAI stores. Tool inputs and results stay
    // local; piping them here could exceed the CLI hook input limit.
    await ctx.tool.hook("execute.before", (event) => send(repo, "tool-before", { sessionId: event.sessionID, tool: event.tool }))
    await ctx.tool.hook("execute.after", (event) => send(repo, "tool-after", {
      sessionId: event.sessionID,
      tool: event.tool,
      status: event.status,
      error: event.status === "error" ? true : undefined,
    }))
    await ctx.permission.hook("evaluate", (event) => send(repo, "permission", {
      sessionId: event.sessionID,
      action: event.action,
      resources: event.resources?.map(String),
    }))
    await ctx.session.hook("retry", (event) => send(repo, "retry", {
      sessionId: event.sessionID,
      attempt: event.attempt,
      status: event.error?.status,
    }))
  },
})
