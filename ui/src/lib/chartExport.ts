import { api } from './api'
import { saveAs } from './dialogs'
import { localDate } from './i18n.svelte'

export interface ExportLegendItem {
  label: string
  color: string
  dashed?: boolean
}

export interface ChartExportOptions {
  title?: string
  subtitle?: string
  legend?: ExportLegendItem[]
  filename?: string
}

const STYLE_PROPS: readonly [string, keyof CSSStyleDeclaration][] = [
  ['fill', 'fill'],
  ['fill-opacity', 'fillOpacity'],
  ['stroke', 'stroke'],
  ['stroke-width', 'strokeWidth'],
  ['stroke-dasharray', 'strokeDasharray'],
  ['stroke-linecap', 'strokeLinecap'],
  ['stroke-linejoin', 'strokeLinejoin'],
  ['opacity', 'opacity'],
  ['font-family', 'fontFamily'],
  ['font-size', 'fontSize'],
  ['font-weight', 'fontWeight'],
  ['text-anchor', 'textAnchor'],
  ['dominant-baseline', 'dominantBaseline'],
]

function resolveCssColor(value: string, fallback: string, el?: Element): string {
  const trimmed = value.trim()
  if (!trimmed) return fallback
  if (!trimmed.includes('var(') && !trimmed.includes('color-mix(')) return trimmed
  // Resolve arbitrarily nested `var(--a, var(--b))`, chained custom properties, and `color-mix(...)`
  // via the browser's own CSS engine on a tiny off-DOM-flow probe attached to `el`'s parent/body.
  const host = el instanceof HTMLElement ? el : document.body
  if (host) {
    const probe = document.createElement('span')
    probe.style.position = 'absolute'
    probe.style.visibility = 'hidden'
    probe.style.pointerEvents = 'none'
    probe.style.color = trimmed
    host.appendChild(probe)
    const computed = getComputedStyle(probe).color
    probe.remove()
    if (computed && !computed.includes('var(')) return computed
  }
  return fallback
}

function themePalette(el?: Element) {
  const pick = (name: string, fb: string) => resolveCssColor(`var(${name})`, fb, el)
  return {
    bg: pick('--surface', '#ffffff'),
    border: pick('--hairline-strong', 'rgba(128,128,128,0.25)'),
    ink: pick('--ink', '#111827'),
    ink2: pick('--ink-2', '#4b5563'),
    ink3: pick('--ink-3', '#6b7280'),
    font: getComputedStyle(document.body).fontFamily || 'system-ui, -apple-system, sans-serif',
    seq: [0, 1, 2, 3, 4, 5, 6].map((i) => pick(`--seq-${i}`, '#3b82f6')),
  }
}

function inlineSvgStyles(orig: Element, clone: Element) {
  const origKids = Array.from(orig.children)
  const cloneKids = Array.from(clone.children)
  const cs = getComputedStyle(orig)
  const isDimCol = orig.classList.contains('col') && orig.classList.contains('dim')
  const isSelBarPath = orig.tagName.toLowerCase() === 'path' && orig.parentElement?.classList.contains('col') && orig.parentElement.classList.contains('sel')
  for (const [attr, prop] of STYLE_PROPS) {
    if (isDimCol && attr === 'opacity') {
      clone.setAttribute('opacity', '1')
      continue
    }
    if (isSelBarPath && (attr === 'stroke' || attr === 'stroke-width')) {
      continue
    }
    const val = cs[prop]
    if (typeof val === 'string' && val && val !== 'none' && val !== 'normal') {
      clone.setAttribute(attr, val)
    } else if ((attr === 'fill' || attr === 'stroke') && val === 'none') {
      clone.setAttribute(attr, 'none')
    }
  }
  for (let i = cloneKids.length - 1; i >= 0; i--) {
    const ok = origKids[i]
    const ck = cloneKids[i]
    if (!ok || !ck) continue
    if (ck.getAttribute('data-export-ignore') === 'true') {
      ck.remove()
      continue
    }
    inlineSvgStyles(ok, ck)
  }
}

function drawRoundedRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  ctx.beginPath()
  ctx.moveTo(x + r, y)
  ctx.lineTo(x + w - r, y)
  ctx.quadraticCurveTo(x + w, y, x + w, y + r)
  ctx.lineTo(x + w, y + h - r)
  ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h)
  ctx.lineTo(x + r, y + h)
  ctx.quadraticCurveTo(x, y + h, x, y + h - r)
  ctx.lineTo(x, y + r)
  ctx.quadraticCurveTo(x, y, x + r, y)
  ctx.closePath()
}

function drawHeaderAndLegend(
  ctx: CanvasRenderingContext2D,
  pad: number,
  innerW: number,
  palette: ReturnType<typeof themePalette>,
  opts: ChartExportOptions,
  el?: Element,
): number {
  let y = pad
  if (opts.title || opts.subtitle) {
    ctx.textBaseline = 'top'
    ctx.font = `600 15px ${palette.font}`
    const titleW = opts.title ? ctx.measureText(opts.title).width : 0
    ctx.font = `500 11.5px ${palette.font}`
    const subW = opts.subtitle ? ctx.measureText(opts.subtitle).width : 0
    const stackSub = Boolean(opts.title && opts.subtitle && titleW + subW + 12 > innerW)

    if (opts.title) {
      ctx.font = `600 15px ${palette.font}`
      ctx.fillStyle = palette.ink
      ctx.textAlign = 'left'
      ctx.fillText(opts.title, pad, y, innerW)
    }
    if (opts.subtitle) {
      ctx.font = `500 11.5px ${palette.font}`
      ctx.fillStyle = palette.ink3
      if (stackSub) {
        y += 20
        ctx.textAlign = 'left'
        ctx.fillText(opts.subtitle, pad, y, innerW)
        y += 18
      } else {
        ctx.textAlign = 'right'
        ctx.fillText(opts.subtitle, pad + innerW, y + 2, innerW)
        y += 24
      }
    } else {
      y += 24
    }
  }
  const items = opts.legend ?? []
  if (items.length > 0) {
    ctx.font = `500 11.5px ${palette.font}`
    ctx.textBaseline = 'middle'
    ctx.textAlign = 'left'
    let x = pad
    const rowH = 18
    for (const item of items) {
      const tw = ctx.measureText(item.label).width
      const itemW = 16 + tw + 14
      if (x > pad && x + itemW > pad + innerW) {
        x = pad
        y += rowH
      }
      const cy = y + 8
      const color = resolveCssColor(item.color, palette.ink2, el)
      if (item.dashed) {
        ctx.save()
        ctx.strokeStyle = color
        ctx.lineWidth = 2
        ctx.setLineDash([4, 3])
        ctx.beginPath()
        ctx.moveTo(x, cy)
        ctx.lineTo(x + 12, cy)
        ctx.stroke()
        ctx.restore()
      } else {
        ctx.fillStyle = color
        drawRoundedRect(ctx, x, cy - 3.5, 10, 7, 2)
        ctx.fill()
      }
      ctx.fillStyle = palette.ink2
      ctx.fillText(item.label, x + 15, cy)
      x += itemW
    }
    y += rowH + 6
  }
  return y
}

async function canvasToPngBytes(canvas: HTMLCanvasElement): Promise<Uint8Array> {
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, 'image/png'))
  if (!blob) throw new Error('png_encode_failed')
  return new Uint8Array(await blob.arrayBuffer())
}

/** Renders a live SVG chart onto a crisp 2× themed PNG card with title, legend and watermark. */
export async function svgToPngBytes(svg: SVGSVGElement, opts: ChartExportOptions = {}): Promise<Uint8Array> {
  const palette = themePalette(svg)
  const rect = svg.getBoundingClientRect()
  const w = Math.max(120, Math.round(Number(svg.getAttribute('width')) || rect.width || 600))
  const h = Math.max(80, Math.round(Number(svg.getAttribute('height')) || rect.height || 220))

  const clone = svg.cloneNode(true) as SVGSVGElement
  clone.setAttribute('xmlns', 'http://www.w3.org/2000/svg')
  clone.setAttribute('width', String(w))
  clone.setAttribute('height', String(h))
  clone.setAttribute('viewBox', `0 0 ${w} ${h}`)
  inlineSvgStyles(svg, clone)

  const xml = new XMLSerializer().serializeToString(clone)
  // Use a UTF-8 data URI (allowed by Tauri's `img-src 'self' data:` CSP without permitting `blob:`).
  const dataUrl = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(xml)}`
  const img = await new Promise<HTMLImageElement>((resolve, reject) => {
    const i = new Image()
    i.onload = () => resolve(i)
    i.onerror = () => reject(new Error('svg_image_load_failed'))
    i.src = dataUrl
  })

  const scale = 2
  const pad = 20
  const footerH = 18
  // measure header height using a scratch context
  const probe = document.createElement('canvas').getContext('2d')!
  const topY = drawHeaderAndLegend(probe, pad, w, palette, opts, svg)
  const totalW = w + pad * 2
  const totalH = topY + h + footerH + pad

  const canvas = document.createElement('canvas')
  canvas.width = totalW * scale
  canvas.height = totalH * scale
  const ctx = canvas.getContext('2d')
  if (!ctx) throw new Error('canvas_unavailable')
  ctx.scale(scale, scale)

  // rounded card surface
  drawRoundedRect(ctx, 0.5, 0.5, totalW - 1, totalH - 1, 14)
  ctx.fillStyle = palette.bg
  ctx.fill()
  ctx.strokeStyle = palette.border
  ctx.lineWidth = 1
  ctx.stroke()

  const bodyY = drawHeaderAndLegend(ctx, pad, w, palette, opts, svg)
  ctx.drawImage(img, pad, bodyY, w, h)

  ctx.font = `500 10.5px ${palette.font}`
  ctx.fillStyle = palette.ink3
  ctx.textAlign = 'right'
  ctx.textBaseline = 'bottom'
  ctx.fillText('AI Usage Tracker', totalW - pad, totalH - 10)

  return await canvasToPngBytes(canvas)
}

/** Renders the 7×24 weekday × hour activity heatmap onto a crisp 2× themed PNG card. */
export async function heatmapToPngBytes(
  grid: number[][],
  weekdays: string[],
  hours: string[],
  opts: ChartExportOptions & { peakText?: string; el?: Element } = {},
): Promise<Uint8Array> {
  const palette = themePalette(opts.el)
  const scale = 2
  const pad = 20
  const labelW = 42
  const cell = 20
  const gap = 4
  const cols = 24
  const rows = Math.min(7, grid.length)
  const gridW = labelW + cols * (cell + gap) - gap
  const gridH = 18 + rows * (cell + gap) - gap
  const footerH = 26

  const probe = document.createElement('canvas').getContext('2d')!
  const topY = drawHeaderAndLegend(probe, pad, gridW, palette, opts, opts.el)
  const totalW = gridW + pad * 2
  const totalH = topY + gridH + footerH + pad

  const canvas = document.createElement('canvas')
  canvas.width = totalW * scale
  canvas.height = totalH * scale
  const ctx = canvas.getContext('2d')
  if (!ctx) throw new Error('canvas_unavailable')
  ctx.scale(scale, scale)

  drawRoundedRect(ctx, 0.5, 0.5, totalW - 1, totalH - 1, 14)
  ctx.fillStyle = palette.bg
  ctx.fill()
  ctx.strokeStyle = palette.border
  ctx.lineWidth = 1
  ctx.stroke()

  const bodyY = drawHeaderAndLegend(ctx, pad, gridW, palette, opts, opts.el)

  // Hour headers
  ctx.font = `500 10.5px ${palette.font}`
  ctx.fillStyle = palette.ink3
  ctx.textBaseline = 'top'
  ctx.textAlign = 'left'
  for (let h = 0; h < cols; h += 3) {
    const x = pad + labelW + h * (cell + gap)
    ctx.fillText(hours[h] ?? String(h), x, bodyY)
  }

  const max = Math.max(0, ...grid.flat())
  const cellColor = (v: number) =>
    v <= 0 || max <= 0 ? palette.seq[0] : palette.seq[Math.min(6, 1 + Math.floor(Math.sqrt(v / max) * 5.999))]

  for (let r = 0; r < rows; r++) {
    const y = bodyY + 18 + r * (cell + gap)
    ctx.fillStyle = palette.ink3
    ctx.textAlign = 'left'
    ctx.textBaseline = 'middle'
    ctx.fillText(weekdays[r] ?? '', pad, y + cell / 2)
    const row = grid[r] ?? []
    for (let h = 0; h < cols; h++) {
      const x = pad + labelW + h * (cell + gap)
      ctx.fillStyle = cellColor(row[h] ?? 0)
      drawRoundedRect(ctx, x, y, cell, cell, 4)
      ctx.fill()
    }
  }

  // Footer: peak text left, color ramp + watermark right
  const footY = totalH - pad - 4
  const wm = 'AI Usage Tracker'
  ctx.font = `500 10.5px ${palette.font}`
  const wmW = ctx.measureText(wm).width
  const sw = 10
  const swGap = 3
  const rampW = palette.seq.length * (sw + swGap) - swGap
  const rampX = totalW - pad - wmW - 14 - rampW

  if (opts.peakText) {
    ctx.font = `500 11px ${palette.font}`
    ctx.fillStyle = palette.ink2
    ctx.textAlign = 'left'
    ctx.textBaseline = 'bottom'
    ctx.fillText(opts.peakText, pad, footY, Math.max(40, rampX - pad - 12))
  }

  for (let i = 0; i < palette.seq.length; i++) {
    ctx.fillStyle = palette.seq[i]
    drawRoundedRect(ctx, rampX + i * (sw + swGap), footY - sw - 1, sw, sw, 2.5)
    ctx.fill()
  }

  ctx.fillStyle = palette.ink3
  ctx.textAlign = 'right'
  ctx.textBaseline = 'bottom'
  ctx.fillText(wm, totalW - pad, footY)

  return await canvasToPngBytes(canvas)
}

export function slugFilename(title?: string): string {
  const folded = (title ?? 'chart')
    .normalize('NFD')
    .replace(/\p{M}/gu, '')
    .replace(/[ıİ]/g, 'i')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
    .replace(/-+$/, '')
  return `AI-Usage_${folded || 'chart'}_${localDate()}.png`
}

export async function copyChartPng(bytes: Uint8Array): Promise<void> {
  await api.copyImage(bytes)
}

export async function saveChartPng(bytes: Uint8Array, title?: string): Promise<boolean> {
  const path = await saveAs(slugFilename(title), 'PNG', 'png')
  if (!path) return false
  await api.saveImage(path, bytes)
  return true
}
