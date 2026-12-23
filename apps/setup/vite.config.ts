import react from '@vitejs/plugin-react';
import { defineConfig } from 'vite';

// The setup's page. 1431 rather than the editor's 1421, so both dev servers can
// run at once, and `strictPort` because `tauri.conf.json` names this port: a
// silent move to 1432 would leave the setup window pointing at nothing.
//
// The title bar's symbol is imported from the repository's brand/ folder,
// which is the only unusual thing in this file — see `fs.allow` below.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1431,
    strictPort: true,
    // brand/ lies outside this package, and the dev server refuses to serve a
    // file above its root without being told.
    fs: { allow: ['../..'] },
    watch: {
      ignored: ['**/src-tauri/**', '**/target/**'],
    },
  },
  build: {
    target: 'chrome110',
    // The page is packed into the setup executable, which people download over
    // a slow line often enough; source maps have no reader there.
    sourcemap: false,
  },
});
