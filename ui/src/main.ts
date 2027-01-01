import { mount } from 'svelte'
import { host } from './host'
import { look } from './look.svelte'
import './theme.css'
import './effects.css'
import './styles.css'
import './touch.css'
import './scale.css'
import App from './App.svelte'
import Side from './Side.svelte'

// Одна вшитая страница на два вида: верхняя панель и боковая.
mount(document.documentElement.dataset.view === 'side' ? Side : App, { target: document.body })

// «Стекло и анимации»: выключено — нет ни атрибута (все правила эффектов на нём), ни слежения за мышью.
const root = document.documentElement
let shining = false
function shine(e: PointerEvent) {
  const card = (e.target as Element).closest?.<HTMLElement>('.sheen')
  if (!card) return
  const box = card.getBoundingClientRect()
  card.style.setProperty('--mx', `${e.clientX - box.left}px`)
  card.style.setProperty('--my', `${e.clientY - box.top}px`)
}
host.addEventListener('message', (e: MessageEvent) => {
  const fx = e.data.fx
  if (!fx) return
  look.icons = e.data.iconSet
  look.narrow = e.data.narrow
  root.toggleAttribute('data-narrow', !!e.data.narrow)
  root.toggleAttribute('data-touch', !!e.data.touch)
  // Действующий масштаб считает программа: она знает ширину всего окна, а панель справа — только свою.
  if (e.data.scale > 100) root.dataset.scale = String(e.data.scale)
  else delete root.dataset.scale
  // «Строгий» — это вид без добавок, поэтому пометка есть только у двух других.
  if (e.data.style === 'strict') delete root.dataset.style
  else root.dataset.style = e.data.style
  if (fx.on) {
    root.dataset.effects = 'on'
    root.style.setProperty('--glass', `${fx.glass / 100}`)
    root.style.setProperty('--shine', `${fx.sheen / 100}`)
    root.style.setProperty('--blur-px', `${fx.blur}px`)
    root.style.setProperty('--sat', `${fx.sat}%`)
    root.style.setProperty('--rim', `${fx.rim / 100}`)
    root.style.setProperty('--shadow', `${fx.shadow / 100}`)
    root.style.setProperty('--speed', fx.speed === 'fast' ? '0.6' : fx.speed === 'smooth' ? '1.45' : '1')
  } else {
    delete root.dataset.effects
    root.removeAttribute('style')
  }
  if (fx.on !== shining) {
    shining = fx.on
    if (shining) document.addEventListener('pointermove', shine, { passive: true })
    else document.removeEventListener('pointermove', shine)
  }
})
