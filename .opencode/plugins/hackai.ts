import { Plugin } from "@opencode/plugin"

const send = async (repo: string, event: string, payload: unknown) => {
  const proc = Bun.spawn(["hackai", "harness", "hook", "--repo", repo, "--harness", "opencode", "--event", event], {
    stdin: "pipe", stdout: "ignore", stderr: "ignore",
  })
  proc.stdin.write(JSON.stringify(payload))
  proc.stdin.end()
  await proc.exited
}

export default Plugin.define({
  id: "hackai.local-telemetry",
  async setup(ctx) {
    const repo = ctx.location.directory
    await ctx.session.hook("prompt", (event) => send(repo, "prompt", { sessionId: event.sessionID, prompt: event.prompt.text }))
    await ctx.tool.hook("execute.before", (event) => send(repo, "tool-before", event))
    await ctx.tool.hook("execute.after", (event) => send(repo, "tool-after", event))
    await ctx.permission.hook("evaluate", (event) => send(repo, "permission", event))
    await ctx.session.hook("retry", (event) => send(repo, "retry", event))
  },
})
