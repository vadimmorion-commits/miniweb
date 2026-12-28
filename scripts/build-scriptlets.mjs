// Собирает скриптлеты uBlock Origin в data/scriptlets.json в формате adblock-rust.
// Код uBlock Origin под GPL-3.0: это учитывать при выборе лицензии и раздаче exe.
import { execFileSync } from 'node:child_process'
import { mkdtempSync, rmSync, writeFileSync, mkdirSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { pathToFileURL } from 'node:url'

const COMMIT = '72e9dff4a370fbc93f1499a1d88496dc02de7bbb'
const dir = mkdtempSync(join(tmpdir(), 'ubo-'))
const git = (...args) => execFileSync('git', ['-C', dir, ...args], { stdio: 'pipe' })
try {
  git('init', '-q')
  git('fetch', '-q', '--depth', '1', 'https://github.com/gorhill/uBlock.git', COMMIT)
  git('checkout', '-q', 'FETCH_HEAD')
  const { builtinScriptlets } = await import(pathToFileURL(join(dir, 'src/js/resources/scriptlets.js')))
  const resources = builtinScriptlets.map((s) => ({
    name: s.name,
    aliases: s.aliases ?? [],
    kind: { mime: s.name.endsWith('.fn') ? 'fn/javascript' : 'application/javascript' },
    content: Buffer.from(s.fn.toString()).toString('base64'),
    dependencies: s.dependencies ?? [],
    // Опасные скриптлеты (trusted-*) разрешены только спискам самого uBlock.
    permission: s.requiresTrust ? 1 : 0,
  }))
  const data = join(import.meta.dirname, '..', 'data')
  mkdirSync(data, { recursive: true })
  writeFileSync(join(data, 'scriptlets.json'), JSON.stringify(resources))
  console.log(`скриптлетов: ${resources.length}`)
} finally {
  rmSync(dir, { recursive: true, force: true })
}
