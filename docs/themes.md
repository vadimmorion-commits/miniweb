# Пакет темы (задание для AI Studio)

Один файл `.json` до 16 КБ. Только данные: всё, кроме перечисленного, игнорируется.

```json
{
  "name": "Название (до 40 знаков)",
  "radius": 8,
  "light": { "frame": "#dfe1e5", "surface": "#f6f7f9", "field": "#ffffff", "border": "#c9ccd1", "text": "#1c1c1e", "warning": "#8a4b00", "danger": "#a00000" },
  "dark":  { "frame": "#1e1f22", "surface": "#2b2d31", "field": "#1e1f22", "border": "#4a4d53", "text": "#e6e6e8", "warning": "#ffb454", "danger": "#ff7b72" }
}
```

- `frame` — ряд вкладок, `surface` — панели, `field` — поля ввода, `border` — линии, `text` — текст,
  `warning` — сообщения, `danger` — опасное; `radius` — скругление, 0–16.
- Все семь цветов в обоих вариантах обязательны, только вида `#rrggbb`.
- Программа не примет тему, если контраст меньше 4,5:1: `text` на `frame`, `surface`, `field`;
  `warning` и `danger` на `surface`.
