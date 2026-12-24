import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const host = process.env.TAURI_DEV_HOST;

/** Lumi Lite has no characters, so their portraits stay out of the build. */
const noPortraits: Plugin = {
  name: "no-portraits",
  generateBundle(_, bundle) {
    for (const file of Object.keys(bundle)) if (file.endsWith(".webp")) delete bundle[file];
  },
};

export default defineConfig(({ mode }) => ({
  plugins: [react(), mode === "lite" && noPortraits],
  clearScreen: false,
  // Fonts stay separate files: the content policy does not allow data: fonts.
  build: { assetsInlineLimit: 0, target: "chrome111", chunkSizeWarningLimit: 1200 },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
}));
