// Shared by release.mjs and sign-release.mjs so both write the same update addresses.
import { spawnSync } from 'node:child_process'
import { createHash, createPublicKey, verify } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'

// The project's Tauri CLI, started by node itself: no shell, so paths reach it unchanged.
export function tauri(repo, args, env) {
  return spawnSync(process.execPath, [join(repo, 'ui', 'node_modules', '@tauri-apps', 'cli', 'tauri.js'), ...args], { cwd: repo, env, stdio: 'inherit' })
}

// the updater looks up `{os}-{arch}-{bundle type}` first, then `{os}-{arch}`
export const kinds = [
  [/_x64-setup\.exe$/, () => ['windows-x86_64']],
  [/_universal\.app\.tar\.gz$/, () => ['darwin-aarch64', 'darwin-x86_64']],
  [/_(aarch64|x64)\.app\.tar\.gz$/, (a) => [a === 'x64' ? 'darwin-x86_64' : 'darwin-aarch64']],
  [/_(aarch64|x86_64)\.deb$/, (a) => [`linux-${a}-deb`]],
  [/_(aarch64|x86_64)\.rpm$/, (a) => [`linux-${a}-rpm`]],
  [/_(aarch64|x86_64)\.AppImage$/, (a) => [`linux-${a}-appimage`, `linux-${a}`]],
]

/** The manifest keys a release file serves, empty for a file the updater does not know. */
export function keysOf(file) {
  const kind = kinds.find(([re]) => re.test(file))
  return kind ? kind[1](file.match(kind[0])[1]) : []
}

/** The signed trusted comment: always a minisign signature's third line, never another line that merely starts like one. */
export function trustedComment(signature) {
  const line = Buffer.from(signature, 'base64').toString('utf8').split('\n')[2] ?? ''
  return line.startsWith('trusted comment: ') ? line : ''
}

const packageType = (f) => ['-setup.exe', '.app.tar.gz', '.deb', '.rpm', '.AppImage'].find((s) => f.endsWith(s))

/**
 * minisign, as the updater checks it: the key the app trusts (`pubkey`, as in tauri.conf.json), a
 * signature over the file (BLAKE2b-512 of it for "ED") when `file` is given, and a second signature
 * over the trusted comment that carries the version. Why it fails, or null.
 */
export function signatureProblem(pubkey, file, signature) {
  const lines = (b64) => Buffer.from(b64, 'base64').toString('utf8').split('\n')
  const pub = Buffer.from(lines(pubkey)[1] ?? '', 'base64')
  const publicKey = createPublicKey({ key: Buffer.concat([Buffer.from('302a300506032b6570032100', 'hex'), pub.subarray(10, 42)]), format: 'der', type: 'spki' })
  const [, sigLine = '', trustedLine = '', globalLine = ''] = lines(signature)
  const sig = Buffer.from(sigLine, 'base64')
  if (sig.length !== 74 || !sig.subarray(2, 10).equals(pub.subarray(2, 10))) return 'is not made with the key the app trusts'
  if (file) {
    const data = readFileSync(file)
    const signed = sig.subarray(0, 2).toString() === 'ED' ? createHash('blake2b512').update(data).digest() : data
    if (!verify(null, signed, publicKey, sig.subarray(10))) return 'does not match the file (was the file changed after signing?)'
  }
  if (!trustedLine.startsWith('trusted comment: ')) return 'has no trusted comment'
  const trusted = Buffer.from(trustedLine.replace(/^trusted comment: /, ''), 'utf8')
  if (!verify(null, Buffer.concat([sig.subarray(10), trusted]), publicKey, Buffer.from(globalLine, 'base64'))) return 'has an altered trusted comment'
  return null
}

/** The release file a manifest URL names, or '' when the URL is not written plainly (`href` form) or names a path. */
export function releaseFile(url) {
  let u
  try {
    u = new URL(url)
  } catch {
    return ''
  }
  const raw = u.pathname.slice(u.pathname.lastIndexOf('/') + 1)
  if (url !== u.href || /%2f|%5c/i.test(raw)) return ''
  try {
    const file = decodeURIComponent(raw)
    return /[/\\]/.test(file) ? '' : file
  } catch {
    return ''
  }
}

/**
 * Why a manifest entry built elsewhere cannot be kept for `key`, or null. The URL must name a file
 * of this version directly at `base`, that file must serve `key`, and the signature's trusted
 * comment must name that file. A package signed under another name (Tauri signs its own file names
 * before release.mjs renames them) is kept only as the same kind of package, of this version if
 * its name has one, and only when its bytes are at hand (`bytes`) to be checked against it.
 */
export function carriedProblem(key, url, comment, base, version, { bytes = false } = {}) {
  const file = releaseFile(url)
  const u = file ? new URL(url) : null
  const root = new URL(base)
  const at = (x) => x.origin + x.pathname.slice(0, x.pathname.lastIndexOf('/'))
  if (!u || u.search || u.hash || u.username || u.password || at(u) !== root.origin + root.pathname.replace(/\/$/, '') || !file.includes(`_${version}_`)) {
    return `points to ${url || 'nothing'}, not a v${version} file at ${base}`
  }
  if (!keysOf(file).includes(key)) return `points to ${file}, which is not a ${key} package`
  if (!comment.startsWith('trusted comment: ')) return 'has no trusted comment'
  const fields = comment.slice('trusted comment: '.length).split('\t')
  if (!fields.includes(`version:${version}`)) return `is not bound to v${version}`
  const signed = fields.find((f) => f.startsWith('file:'))?.slice(5) ?? ''
  if (signed === file) return null
  const named = signed.match(/[_-](\d+\.\d+\.\d+)/)?.[1]
  if (!packageType(signed) || packageType(signed) !== packageType(file) || (named && named !== version)) return `has a signature made for ${signed || 'no named file'}, not ${file}`
  return bytes ? null : `was signed as ${signed} before it was renamed to ${file}, so only its bytes can show it is that package: keep the release files next to their latest.json`
}

// Where the release files are downloaded from: next to a fixed `endpoint`, or the GitHub release
// of this version. null when config/updates.json names neither, so no latest.json is written.
export function releaseBase(repo, version) {
  const updates = JSON.parse(readFileSync(join(repo, 'config', 'updates.json'), 'utf8'))
  if (updates.endpoint?.startsWith('https://')) return { base: updates.endpoint.slice(0, updates.endpoint.lastIndexOf('/')), updates }
  if (/^[\w.-]+\/[\w.-]+$/.test(updates.github_repo ?? '')) return { base: `https://github.com/${updates.github_repo}/releases/download/v${version}`, updates }
  return { base: null, updates }
}
