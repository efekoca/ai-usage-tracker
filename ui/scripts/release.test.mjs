import { createHash, generateKeyPairSync, sign } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { gzipSync } from 'node:zlib'
import { afterEach, describe, expect, it } from 'vitest'
import { linuxArch, loadReleaseManifest, parseTarget } from './release.mjs'

const base = 'https://github.com/efekoca/ai-usage-tracker/releases/download/v1.11.0'
const version = '1.11.0'

function makeKeypair(idByte = 1) {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519')
  const spki = publicKey.export({ format: 'der', type: 'spki' })
  const rawPub = spki.subarray(spki.length - 32)
  const keyId = Buffer.from([idByte, 2, 3, 4, 5, 6, 7, 8])
  const pubRaw = Buffer.concat([Buffer.from('RW'), keyId, rawPub])
  const pubkey = Buffer.from(`untrusted comment: test key\n${pubRaw.toString('base64')}\n`).toString('base64')
  return { pubkey, privateKey, keyId }
}

function minisign({ privateKey, keyId }, bytes, trustedCommentBody) {
  const prehashed = createHash('blake2b512').update(bytes).digest()
  const fileSig = sign(null, prehashed, privateKey)
  const sigLine = Buffer.concat([Buffer.from('ED'), keyId, fileSig]).toString('base64')
  const globalSig = sign(null, Buffer.concat([fileSig, Buffer.from(trustedCommentBody, 'utf8')]), privateKey).toString('base64')
  const text = `untrusted comment: test\n${sigLine}\ntrusted comment: ${trustedCommentBody}\n${globalSig}\n`
  return Buffer.from(text, 'utf8').toString('base64')
}

const tarGz = (files) => {
  const parts = []
  for (const [name, body] of files) {
    const h = Buffer.alloc(512)
    h.write(name, 0)
    h.write(`${body.length.toString(8).padStart(11, '0')}\0`, 124)
    h.write('0', 156)
    h.write('ustar\u000000', 257)
    parts.push(h, body, Buffer.alloc((512 - (body.length % 512)) % 512))
  }
  return gzipSync(Buffer.concat([...parts, Buffer.alloc(1024)]))
}
const [ARM, INTEL] = [0x0100000c, 0x01000007]
const thin = (cpu) => {
  const b = Buffer.alloc(32)
  b.writeUInt32LE(0xfeedfacf, 0)
  b.writeUInt32LE(cpu, 4)
  return b
}
const fat = (...cpus) => {
  const b = Buffer.alloc(8 + 20 * cpus.length)
  b.writeUInt32BE(0xcafebabe, 0)
  b.writeUInt32BE(cpus.length, 4)
  cpus.forEach((c, i) => b.writeUInt32BE(c, 8 + 20 * i))
  return b
}
const macArchive = (program) =>
  tarGz([
    ['AI Usage Tracker.app/Contents/Info.plist', Buffer.from('<plist/>')],
    ['AI Usage Tracker.app/Contents/MacOS/ai-usage-tracker', program],
  ])

const tempDirs = []
const makeTemp = () => {
  const dir = mkdtempSync(join(tmpdir(), 'aiut-release-test-'))
  tempDirs.push(dir)
  return dir
}
afterEach(() => {
  while (tempDirs.length) rmSync(tempDirs.pop(), { recursive: true, force: true })
})

const failErr = (msg) => {
  throw new Error(msg)
}

describe('parseTarget and linuxArch', () => {
  it('parses --target in space and equals forms and defaults macOS to universal', () => {
    expect(parseTarget(['--target', 'aarch64-unknown-linux-gnu'], false)).toEqual({ target: 'aarch64-unknown-linux-gnu', explicit: true })
    expect(parseTarget(['--target=x86_64-unknown-linux-musl'], false)).toEqual({ target: 'x86_64-unknown-linux-musl', explicit: true })
    expect(parseTarget([], true)).toEqual({ target: 'universal-apple-darwin', explicit: false })
    expect(parseTarget([], false)).toEqual({ target: null, explicit: false })
  })

  it('derives Linux arch from --target rather than host process.arch', () => {
    expect(linuxArch('aarch64-unknown-linux-gnu', 'x64')).toBe('aarch64')
    expect(linuxArch('x86_64-unknown-linux-gnu', 'arm64')).toBe('x86_64')
    expect(linuxArch('aarch64-unknown-linux-musl', 'x64')).toBe('aarch64')
    expect(linuxArch('arm64-unknown-linux-gnu', 'x64')).toBe('aarch64')
    expect(linuxArch(null, 'x64')).toBe('x86_64')
    expect(linuxArch(null, 'arm64')).toBe('aarch64')
  })
})

describe('loadReleaseManifest', () => {
  it('rejects missing, malformed, and wrong-version manifests via fail()', () => {
    const dir = makeTemp()
    const kp = makeKeypair()
    const opts = (manifestPath) => ({ manifestPath, version, base, pubkey: kp.pubkey, platforms: {}, fail: failErr })

    expect(loadReleaseManifest(opts(undefined))).toBeNull()
    expect(() => loadReleaseManifest(opts(join(dir, 'missing.json')))).toThrow(/does not exist/)

    const badJson = join(dir, 'bad.json')
    writeFileSync(badJson, '{not json')
    expect(() => loadReleaseManifest(opts(badJson))).toThrow(/not valid JSON/)

    const wrongVer = join(dir, 'old.json')
    writeFileSync(wrongVer, JSON.stringify({ version: '1.10.0', platforms: {} }))
    expect(() => loadReleaseManifest(opts(wrongVer))).toThrow(/is for v1\.10\.0, not v1\.11\.0/)
  })

  it('validates carried entries with carriedProblem, signatureProblem, and archProblem', () => {
    const dir = makeTemp()
    const kp = makeKeypair(1)
    const otherKp = makeKeypair(2)
    const asset = `AI-Usage-Tracker_${version}_x64-setup.exe`
    const payload = Buffer.from('setup-bytes')
    writeFileSync(join(dir, asset), payload)
    const sig = minisign(kp, payload, `timestamp:1\tfile:${asset}\tversion:${version}`)

    const manifestPath = join(dir, 'latest.json')
    const writeManifest = (platforms) => writeFileSync(manifestPath, JSON.stringify({ version, platforms }))
    const load = (platforms = {}) => loadReleaseManifest({ manifestPath, version, base, pubkey: kp.pubkey, platforms, fail: failErr })

    // valid carried Windows entry passes
    writeManifest({ 'windows-x86_64': { url: `${base}/${asset}`, signature: sig } })
    expect(load().version).toBe(version)

    // wrong URL triggers carriedProblem
    writeManifest({ 'windows-x86_64': { url: `https://evil.example/${asset}`, signature: sig } })
    expect(() => load()).toThrow(/points to/)

    // wrong signing key triggers signatureProblem
    const wrongSig = minisign(otherKp, payload, `timestamp:1\tfile:${asset}\tversion:${version}`)
    writeManifest({ 'windows-x86_64': { url: `${base}/${asset}`, signature: wrongSig } })
    expect(() => load()).toThrow(/not made with the key the app trusts/)

    // modified local bytes trigger signatureProblem
    writeFileSync(join(dir, asset), Buffer.from('tampered'))
    writeManifest({ 'windows-x86_64': { url: `${base}/${asset}`, signature: sig } })
    expect(() => load()).toThrow(/does not match the file/)

    // key being replaced by the current build is skipped
    expect(load({ 'windows-x86_64': { signature: 'new', asset } }).version).toBe(version)

    // Mac archive missing x86_64 slice triggers archProblem
    const macAsset = `AI-Usage-Tracker_${version}_universal.app.tar.gz`
    const armOnly = macArchive(thin(ARM))
    writeFileSync(join(dir, macAsset), armOnly)
    const macSig = minisign(kp, armOnly, `timestamp:1\tfile:${macAsset}\tversion:${version}`)
    writeManifest({ 'darwin-aarch64': { url: `${base}/${macAsset}`, signature: macSig } })
    expect(() => load()).toThrow(/built for arm64, not x86_64/)

    // valid universal Mac archive passes
    const universal = macArchive(fat(INTEL, ARM))
    writeFileSync(join(dir, macAsset), universal)
    const okMacSig = minisign(kp, universal, `timestamp:1\tfile:${macAsset}\tversion:${version}`)
    writeManifest({ 'darwin-aarch64': { url: `${base}/${macAsset}`, signature: okMacSig } })
    expect(load().version).toBe(version)
  })

  it('validates RELEASE_MANIFEST before deleting the bundled .app', () => {
    const src = readFileSync(new URL('./release.mjs', import.meta.url), 'utf8')
    const validateAt = src.indexOf('loadReleaseManifest({')
    const deleteAppAt = src.indexOf('rmSync(join(bundle, \'macos\', `${conf.productName}.app`)')
    expect(validateAt).toBeGreaterThan(0)
    expect(deleteAppAt).toBeGreaterThan(validateAt)
  })
})
