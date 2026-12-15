import { resolve } from 'node:path'
import { defineConfig, externalizeDepsPlugin } from 'electron-vite'
import vue from '@vitejs/plugin-vue'

const root = __dirname

export default defineConfig({
  main: {
    plugins: [externalizeDepsPlugin()],
    build: {
      lib: {
        entry: resolve(root, 'electron/main/index.ts')
      }
    },
    resolve: {
      alias: {
        '@shared': resolve(root, 'shared')
      }
    }
  },
  preload: {
    plugins: [externalizeDepsPlugin()],
    build: {
      lib: {
        entry: resolve(root, 'electron/preload/index.ts')
      },
      rollupOptions: {
        output: {
          format: 'cjs',
          entryFileNames: 'index.cjs'
        }
      }
    },
    resolve: {
      alias: {
        '@shared': resolve(root, 'shared')
      }
    }
  },
  renderer: {
    root,
    appType: 'mpa',
    build: {
      rollupOptions: {
        input: {
          index: resolve(root, 'desktop.html')
        }
      }
    },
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
        }
      }
    ],
    resolve: {
      alias: {
        '@': resolve(root, 'src'),
        '@shared': resolve(root, 'shared')
      }
    },
    server: {
      port: 5175
    }
  }
})
