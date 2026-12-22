import { defineConfig } from "vite";
export default defineConfig({ root: import.meta.dirname, base: "./", build: { outDir: "../build/bench", emptyOutDir: true, assetsInlineLimit: 0, target: "es2022" }, server: { fs: { allow: ["../.."] } } });
