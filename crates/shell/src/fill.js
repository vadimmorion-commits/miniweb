((data) => {
  // Сайт сверяется раньше всего остального: пока не сверен, пароль не должен проходить ни через что,
  // что страница может подменить (разбор массива, методы, сеттеры). Поэтому объект и только его поля.
  // self.origin у изолированной страницы (CSP sandbox) равен "null", хотя адрес тот же.
  if (location.origin !== data.origin || self.origin !== data.origin) return 'origin'
  const { username, password, auto } = data
  const visible = (e) => !e.disabled && !e.readOnly && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden'
  const set = (e, value) => {
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, value)
    e.dispatchEvent(new Event('input', { bubbles: true }))
    e.dispatchEvent(new Event('change', { bubbles: true }))
  }
  const inputs = [...document.querySelectorAll('input')].filter(visible)
  const secret = inputs.find((e) => e.type === 'password')
  const near = secret?.form ? inputs.filter((e) => e.form === secret.form) : inputs
  const before = secret ? near.slice(0, near.indexOf(secret)) : near
  const texts = before.filter((e) => ['text', 'email', 'tel'].includes(e.type))
  // Без поля пароля (вход в два шага) берём только явное поле имени.
  const login = texts.find((e) => e.autocomplete.includes('username')) ??
    (secret ? texts.at(-1) : texts.find((e) => e.type === 'email' || /user|login|email/i.test(e.name + ' ' + e.id)))
  // Сам по себе не переписывает то, что уже набрано.
  if (auto && secret?.value) return 'typed'
  if (login && username && !(auto && login.value)) set(login, username)
  if (secret && !(auto && login?.value && username && login.value !== username)) set(secret, password)
  return secret ? 'ok' : login && username ? 'user' : 'none'
})
