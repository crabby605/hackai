import { spawn } from 'node:child_process'
import type { PluginAPI } from '@ampcode/plugin'

export const description = 'Collects privacy-preserving local HackAI activity from Amp.'

export default function (amp: PluginAPI) {
  const rootUri = amp.system.workspaceRoot
  if (!rootUri) return
  const repo = amp.helpers.filePathFromURI(rootUri)

  const send = (eventName: string, payload: Record<string, unknown>) => {
    const child = spawn('hackai', ['harness', 'hook', '--repo', repo, '--harness', 'amp', '--event', eventName], {
      stdio: ['pipe', 'ignore', 'pipe'],
    })
    child.on('error', () => amp.logger.log('HackAI local hook could not start.'))
    child.stdin.on('error', () => amp.logger.log('HackAI local hook could not receive the event.'))
    child.stderr.setEncoding('utf8')
    child.stderr.on('data', (message) => amp.logger.log(message.trim()))
    child.stdin.end(JSON.stringify(payload))
  }

  amp.on('session.start', (event) => {
    send('session-start', { session_id: event.thread.id })
  })
  amp.on('agent.start', (event) => {
    send('user-prompt', { session_id: event.thread.id, prompt: event.message })
  })
  amp.on('tool.result', (event) => {
    send('post-tool', { session_id: event.thread.id, tool: event.tool, status: event.status })
  })
  amp.on('agent.end', (event) => {
    send('turn-end', { session_id: event.thread.id, status: event.status })
  })
}
