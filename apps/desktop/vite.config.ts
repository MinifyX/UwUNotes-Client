import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vite';

// Tauri drives the dev server, so the port is fixed and failures must be loud:
// silently moving to 1422 would leave the app pointing at nothing. 1421 rather
// than 1420, so UwUNotes and UwUSSH can run side by side.
export default defineConfig({
  // Tailwind for the suite's components (@uwusuite/design); the app's own
  // chrome is plain CSS against the same tokens.
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**', '**/target/**'],
    },
  },
  resolve: {
    alias: [
      // The dictionary packages only export a Node loader that reads its files
      // with `fs`; the spell checker's worker imports the files themselves.
      {
        find: /^dictionary-(de|en)\/(index\.(?:aff|dic))/,
        replacement: fileURLToPath(new URL('./node_modules/dictionary-$1/$2', import.meta.url)),
      },
    ],
  },
  // ES workers, so the spell checker's worker can import each dictionary as
  // its own chunk on demand.
  worker: { format: 'es' },
  build: {
    target: 'chrome110',
    // Source maps would be packed into the release binary for nothing: the
    // source is public anyway, and dev builds have them regardless.
    sourcemap: false,
  },
});
