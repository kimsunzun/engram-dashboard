// A press on a scroll bar while a name is edited in a row (the library list, the agent tree): the browser gives the focus to the box that scrolls, which
//   would end the edit. The two screens keep the focus where it is by `preventDefault` on the mousedown; the bar scrolls all the same.

/** Whether `e` is on a scroll bar of the element it is told on. */
export function onScrollbar(e: MouseEvent): boolean {
  const el = e.target
  if (!(el instanceof HTMLElement)) return false
  const scrolls = (overflow: string) => overflow === 'auto' || overflow === 'scroll'
  const { overflowX, overflowY } = getComputedStyle(el)
  const { left, top } = el.getBoundingClientRect()
  return (
    (scrolls(overflowY) && el.offsetWidth > el.clientWidth && e.clientX - left - el.clientLeft >= el.clientWidth) ||
    (scrolls(overflowX) && el.offsetHeight > el.clientHeight && e.clientY - top - el.clientTop >= el.clientHeight)
  )
}
