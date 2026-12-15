import { resolve } from 'node:path'
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

const root = __dirname

export default defineConfig({
  plugins: [
    vue(),
    {
      name: 'desktop-entry-redirect',
      configureServer(server) {
        server.middlewares.use((req, res, next) => {
          const url = req.url ?? ''
          if (url === '/' || url.startsWith('/index.html')) {
            res.statusCode = 302
            res.setHeader('Location', '/desktop.html')
            res.end()
            return
          }
          next()
        })
      },
      configurePreviewServer(server) {
        server.middlewares.use((req, res, next) => {
          const url = req.url ?? ''
          if (url === '/' || url.startsWith('/index.html')) {
            res.statusCode = 302
            res.setHeader('Location', '/desktop.html')
            res.end()
            return
          }
          next()
        })
      }
    }
  ],
  root,
  appType: 'mpa',
  publicDir: 'public',
  // Browser preview defaults to Fixture so shell/login can be exercised without a backend.
  // Override with VITE_DESKTOP_PLATFORM=web|fixture. Electron still prefers window.devSphere.
  define: {
    'import.meta.env.VITE_DESKTOP_PLATFORM': JSON.stringify(
      process.env.VITE_DESKTOP_PLATFORM || 'fixture'
    )
  },
  resolve: {
    alias: {
      '@': resolve(root, 'src'),
      '@shared': resolve(root, 'shared')
    }
  },
  build: {
    outDir: 'dist-desktop',
    emptyOutDir: true,
    rollupOptions: {
      input: {
        index: resolve(root, 'desktop.html')
      }
    }
  },
  server: {
    host: '127.0.0.1',
    port: 5175,
    strictPort: true
  },
  preview: {
    host: '127.0.0.1',
    port: 4175,
    strictPort: true
  }
})
