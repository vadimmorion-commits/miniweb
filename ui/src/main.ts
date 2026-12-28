import { mount } from 'svelte'
import './theme.css'
import App from './App.svelte'
import Side from './Side.svelte'

// Одна вшитая страница на два вида: верхняя панель и боковая.
mount(document.documentElement.dataset.view === 'side' ? Side : App, { target: document.body })
