import { send } from './host'

/** Нажали на кнопку панели и повели или долго держат: тащат окно, а не нажимают. */
export function windowDrag(node: HTMLElement) {
  const HOLD = 2000
  let start: { x: number; y: number } | null = null
  let cancelled = false
  let timer = 0
  const stop = () => {
    start = null
    clearTimeout(timer)
  }
  const down = (e: PointerEvent) => {
    stop()
    cancelled = false
    const t = e.target as HTMLElement
    // В поле выделяют текст, а в «Изменить вид» переставляют сами кнопки.
    if (e.button !== 0 || e.pointerType !== 'mouse' || !t.closest('button') || t.closest('.handle, .editing .badge')) return
    start = { x: e.clientX, y: e.clientY }
    timer = setTimeout(() => (cancelled = true), HOLD)
  }
  const move = (e: PointerEvent) => {
    if (!start || Math.hypot(e.clientX - start.x, e.clientY - start.y) < 6) return
    stop()
    cancelled = true
    send('window', { action: 'drag' })
  }
  const click = (e: MouseEvent) => {
    // detail 0 — нажали с клавиатуры.
    if (!cancelled || !e.detail) return
    cancelled = false
    e.preventDefault()
    e.stopPropagation()
  }
  node.addEventListener('pointerdown', down, true)
  node.addEventListener('click', click, true)
  window.addEventListener('pointermove', move)
  window.addEventListener('pointerup', stop)
  return {
    destroy() {
      stop()
      node.removeEventListener('pointerdown', down, true)
      node.removeEventListener('click', click, true)
      window.removeEventListener('pointermove', move)
      window.removeEventListener('pointerup', stop)
    },
  }
}
