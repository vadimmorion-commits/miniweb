// Команды уходят в Rust, оттуда приходит всё состояние целиком.
export const host = (window as any).chrome.webview
export const send = (cmd: string, args: object = {}) => host.postMessage({ cmd, ...args })

// Тема приходит вместе с состоянием; стили составлены программой только из проверенных чисел.
const theme = document.createElement('style')
host.addEventListener('message', (e: MessageEvent) => {
  const css = e.data.themeCss
  if (css === undefined) return
  if (theme.textContent !== css) theme.textContent = css
  if (!theme.isConnected) document.head.append(theme)
})
