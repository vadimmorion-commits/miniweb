import { svelte } from '@sveltejs/vite-plugin-svelte'
import { defineConfig } from 'vite'
import { viteSingleFile } from 'vite-plugin-singlefile'

// Всё в одном index.html: он вшивается в exe.
export default defineConfig({ plugins: [svelte(), viteSingleFile()] })
