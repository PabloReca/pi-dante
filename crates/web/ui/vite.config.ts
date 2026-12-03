import { svelte } from '@sveltejs/vite-plugin-svelte'
import tailwindcss from '@tailwindcss/vite'
import { defineConfig } from 'vite'

export default defineConfig({
  plugins: [tailwindcss(), svelte()],
  build: { assetsInlineLimit: 0 },
  server: { proxy: { '/api': process.env.PI ?? 'http://localhost:8080' } },
})
