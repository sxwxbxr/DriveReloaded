import { spawn, type ChildProcess } from 'node:child_process'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { createInterface } from 'node:readline'
import { E2E_ORIGIN } from '../playwright.config.ts'

const SERVER_BIN = process.env.DR_SERVER_BIN ?? '../target/debug/drivereloaded-server'

/**
 * Startet den echten Server mit leerer Ablage und gebauter Weboberfläche (`npm run build`).
 * Der erste Start legt eine Admin-Einladung an und schreibt sie ins Log; die Tests lesen sie
 * aus `DR_INVITE_URL`.
 */
export default async function startServer(): Promise<() => Promise<void>> {
  const dataDir = await mkdtemp(join(tmpdir(), 'dr-e2e-'))
  const server = spawn(SERVER_BIN, {
    env: { ...process.env, DR_DATA_DIR: dataDir, DR_WEB_DIR: 'dist', DR_BIND: '127.0.0.1:8090', DR_ORIGIN: E2E_ORIGIN, NO_COLOR: '1' },
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  const stop = async () => {
    server.kill()
    await rm(dataDir, { recursive: true, force: true })
  }
  try {
    process.env.DR_INVITE_URL = await inviteFromLog(server)
  } catch (error) {
    await stop()
    throw error
  }
  return stop
}

function inviteFromLog(server: ChildProcess): Promise<string> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('Server hat nach 10 s keine Einladung geloggt')), 10_000)
    const fail = (error: Error) => {
      clearTimeout(timer)
      reject(error)
    }
    server.once('error', fail)
    server.once('exit', (code) => fail(new Error(`Server beendet (Code ${code}) ohne Einladung`)))
    for (const stream of [server.stdout!, server.stderr!]) {
      createInterface({ input: stream }).on('line', (line) => {
        const url = line.match(/https?:\/\/\S+\/einladung\/[\w-]+/)?.[0]
        if (url) {
          clearTimeout(timer)
          resolve(url)
        }
      })
    }
  })
}
