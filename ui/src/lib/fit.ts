/**
 * Drops a table's optional columns in turn while it is wider than its box, so a value longer than
 * a page's width steps planned for (a date in another format, a larger sum) never makes the table
 * scroll sideways. `order` names the columns' classes in the order they go; the box's `data-fit`
 * lists the ones dropped, and app.css hides them and shows the row's details button.
 */
export function fitColumns(box: HTMLElement, order: string[] = ['opt', 'opt2', 'opt3', 'opt4', 'opt5']) {
  let classes = order
  const run = () => {
    const dropped: string[] = []
    box.dataset.fit = ''
    for (const c of classes) {
      if (box.scrollWidth <= box.clientWidth + 1) break
      dropped.push(c)
      box.dataset.fit = dropped.join(' ')
    }
  }
  // the box follows the page's width, the table its rows
  const seen = new ResizeObserver(run)
  seen.observe(box)
  const table = box.querySelector('table')
  if (table) seen.observe(table)
  run()
  return {
    update(next: string[]) {
      classes = next
      run()
    },
    destroy: () => seen.disconnect(),
  }
}
