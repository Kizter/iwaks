import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

/**
 * Drop the `.woff` fallbacks fontsource lists next to every `.woff2`. WebView2
 * never asks for them, and Mochiy Pop alone would add 4 MB to the installer.
 */
const woff2Only = {
  name: "iwaks:woff2-only",
  enforce: "pre" as const,
  transform(code: string, id: string) {
    if (!/@fontsource[^?]*\.css/.test(id)) return null;
    return { code: code.replace(/,\s*url\([^)]*\.woff\)\s*format\('woff'\)/g, ""), map: null };
  },
};

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [react(), woff2Only],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // Small fonts would become `data:` URLs, which the CSP does not allow (#41).
  build: { assetsInlineLimit: 0 },
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },

  // Tests run in jsdom so React components can be rendered without a browser.
  // Kept in this file (rather than a separate vitest.config) so the test run and
  // the app build cannot drift apart on plugins or aliases.
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["./src/test-setup.ts"],
    include: ["src/**/*.test.ts", "src/**/*.test.tsx"],
  },
}));
