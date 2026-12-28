// Команды уходят в Rust, оттуда приходит всё состояние целиком.
export const host = (window as any).chrome.webview
export const send = (cmd: string, args: object = {}) => host.postMessage({ cmd, ...args })
