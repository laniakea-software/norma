import type { Plugin } from "vite";
/**
 * Inlines the splash background CSS into index.html so the correct background
 * is painted before the JS/CSS bundle loads (avoids a white flash). The hex
 * values live only in app/index.css — this plugin extracts them and injects
 * them into the HTML head at build/dev time, keeping index.html free of theme
 * configuration.
 */
export declare function inlineSplashCss(): Plugin;
