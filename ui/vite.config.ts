import { defineConfig } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'

export default defineConfig({
  plugins: [svelte()],
  build: { target: ['chrome100', 'safari15'], assetsInlineLimit: 0, modulePreload: { polyfill: false } },
})
