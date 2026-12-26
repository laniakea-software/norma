import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import type { Plugin } from "vite";

/**
 * Inlines the splash background CSS into index.html so the correct background
 * is painted before the JS/CSS bundle loads (avoids a white flash). The hex
 * values live only in app/index.css — this plugin extracts them and injects
 * them into the HTML head at build/dev time, keeping index.html free of theme
 * configuration.
 */
export function inlineSplashCss(): Plugin {
  return {
    name: "norma:inline-splash-css",
    transformIndexHtml(html) {
      const cssPath = resolve(process.cwd(), "app/index.css");
      const css = readFileSync(cssPath, "utf-8");
      const light = css
        .match(/--splash-background-light:\s*([^;]+);/)?.[1]
        ?.trim();
      const dark = css
        .match(/--splash-background-dark:\s*([^;]+);/)?.[1]
        ?.trim();
      if (!light || !dark) {
        throw new Error(
          "Could not find --splash-background-light/--splash-background-dark in app/index.css",
        );
      }
      const style = [
        "<style>",
        ":root {",
        `  --splash-background-light: ${light};`,
        `  --splash-background-dark: ${dark};`,
        "}",
        "html {",
        "  background-color: var(--splash-background-light);",
        "}",
        "@media (prefers-color-scheme: dark) {",
        '  html:not([data-theme="light"]) {',
        "    background-color: var(--splash-background-dark);",
        "  }",
        "}",
        "</style>",
      ].join("\n");
      return html.replace("</head>", `${style}\n  </head>`);
    },
  };
}
