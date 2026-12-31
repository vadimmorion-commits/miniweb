/** Листание пальцем вбок: 1 — вперёд (палец влево), -1 — назад. Мышь не трогается. */
export function swipe(node: HTMLElement, turn: (by: number) => void) {
  let start: { x: number; y: number } | null = null
  const begin = (e: TouchEvent) => (start = e.touches.length === 1 ? { x: e.touches[0].clientX, y: e.touches[0].clientY } : null)
  const end = (e: TouchEvent) => {
    if (!start) return
    const dx = e.changedTouches[0].clientX - start.x
    const dy = e.changedTouches[0].clientY - start.y
    start = null
    if (Math.abs(dx) > 50 && Math.abs(dx) > 2 * Math.abs(dy)) turn(dx < 0 ? 1 : -1)
  }
  node.addEventListener('touchstart', begin, { passive: true })
  node.addEventListener('touchend', end, { passive: true })
  return {
    update: (next: (by: number) => void) => (turn = next),
    destroy() {
      node.removeEventListener('touchstart', begin)
      node.removeEventListener('touchend', end)
    },
  }
}
