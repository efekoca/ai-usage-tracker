// Shared by release.mjs and sign-release.mjs so both write the same update addresses.
import { spawnSync } from 'node:child_process'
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
 * Why a manifest entry built elsewhere cannot be kept for `key`, or null. The URL must name a file
 * of this version directly at `base`, that file must serve `key`, and the signature's trusted
 * comment must name that file. Tauri signs the Mac archive under its own unversioned name before
 * release.mjs renames it, so an unversioned signed name only has to be the same kind of package.
 */
export function carriedProblem(key, url, comment, base, version) {
  let u
  try {
    u = new URL(url)
  } catch {
    return `points to ${url || 'nothing'}, not a v${version} file at ${base}`
  }
  const at = u.pathname.lastIndexOf('/')
  const root = new URL(base)
  let file = ''
  try {
    file = decodeURIComponent(u.pathname.slice(at + 1))
  } catch {
    file = ''
  }
  if (u.search || u.hash || u.username || u.password || u.origin + u.pathname.slice(0, at) !== root.origin + root.pathname.replace(/\/$/, '') || !file.includes(`_${version}_`)) {
    return `points to ${url}, not a v${version} file at ${base}`
  }
  if (!keysOf(file).includes(key)) return `points to ${file}, which is not a ${key} package`
  const fields = comment.replace(/^trusted comment: /, '').split('\t')
  if (!fields.includes(`version:${version}`)) return `is not bound to v${version}`
  const signed = fields.find((f) => f.startsWith('file:'))?.slice(5) ?? ''
  // only a name without any version, as Tauri's own, stands for a renamed file
  const unversioned = !/_\d+\.\d+\.\d+/.test(signed)
  const same = unversioned ? !!packageType(signed) && packageType(signed) === packageType(file) : signed === file
  return same ? null : `has a signature made for ${signed || 'no named file'}, not ${file}`
}

// Where the release files are downloaded from: next to a fixed `endpoint`, or the GitHub release
// of this version. null when config/updates.json names neither, so no latest.json is written.
export function releaseBase(repo, version) {
  const updates = JSON.parse(readFileSync(join(repo, 'config', 'updates.json'), 'utf8'))
  if (updates.endpoint?.startsWith('https://')) return { base: updates.endpoint.slice(0, updates.endpoint.lastIndexOf('/')), updates }
  if (/^[\w.-]+\/[\w.-]+$/.test(updates.github_repo ?? '')) return { base: `https://github.com/${updates.github_repo}/releases/download/v${version}`, updates }
  return { base: null, updates }
}
