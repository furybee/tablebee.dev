import { existsSync } from 'node:fs'
import { homedir } from 'node:os'
import { delimiter, join } from 'node:path'
import { run } from '@tauri-apps/cli'

const rustupHome = join(homedir(), '.cargo')
const cargoHomes = new Set([process.env.CARGO_HOME || rustupHome, rustupHome])
const cargoBinary = process.platform === 'win32' ? 'cargo.exe' : 'cargo'
const pathEntries = new Set((process.env.PATH ?? '').split(delimiter).filter(Boolean))

for (const home of cargoHomes) {
  const bin = join(home, 'bin')
  if (existsSync(join(bin, cargoBinary))) pathEntries.add(bin)
}

process.env.PATH = [...pathEntries].join(delimiter)

try {
  await run(process.argv.slice(2), 'npm run tauri --')
} catch (error) {
  console.error(error instanceof Error ? error.message : error)
  process.exitCode = 1
}
