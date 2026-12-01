import { cubicOut } from 'svelte/easing'
import { slide } from 'svelte/transition'

/** A row's details sliding open and shut while they fade, and still for anyone who asked for less motion. */
export function unfold(node: Element) {
  const still = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches
  const s = slide(node, { duration: still ? 0 : 220, easing: cubicOut })
  return { ...s, css: (t: number, u: number) => `${s.css?.(t, u) ?? ''};opacity: ${t}` }
}
