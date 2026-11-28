import type { View } from './store.svelte'

/** The sidebar's pages, which the command palette lists too. */
export const NAV: { section: string; items: { id: View; icon: string }[] }[] = [
  { section: 'nav.section.usage', items: [
    { id: 'overview', icon: 'overview' },
    { id: 'limits', icon: 'limits' },
    { id: 'usage', icon: 'chart' },
    { id: 'sessions', icon: 'sessions' },
    { id: 'tips', icon: 'tips' },
    { id: 'cache', icon: 'cache' },
    { id: 'context', icon: 'context' },
    { id: 'cards', icon: 'share' },
  ] },
  { section: 'nav.section.manage', items: [
    { id: 'automations', icon: 'automations' },
    { id: 'sources', icon: 'sources' },
    { id: 'widget', icon: 'widget' },
    { id: 'menubar', icon: 'menubar' },
    { id: 'settings', icon: 'settings' },
  ] },
]
