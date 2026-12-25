// Roster app build config (v0.1.3 stable).
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Tauri expects a fixed dev port (see src-tauri/tauri.conf.json).
export default defineConfig({
  base: './',
  define: {
    __APP_VERSION__: JSON.stringify('0.1.3'),
  },
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: '0.0.0.0',
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  preview: {
    host: '0.0.0.0',
  },
});
