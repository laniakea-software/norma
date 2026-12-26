import i18n from "i18next";
import { initReactI18next } from "react-i18next";

// Recursively match every <namespace>/locales/<lang>.json under app/.
const localeModules = import.meta.glob("./**/locales/*.json", {
  eager: true,
  import: "default",
}) as Record<string, Record<string, string>>;

// Build { en: { welcome: {...} }, fr: { welcome: {...} } } from the file paths.
const resources: Record<string, Record<string, Record<string, string>>> = {};
const namespaces: string[] = [];

for (const [path, translations] of Object.entries(localeModules)) {
  // path like "./pages/welcome/locales/en.json"
  const parts = path.split("/");
  const lang = parts[parts.length - 1].replace(".json", "");
  const ns = parts[parts.length - 3]; // the directory before "locales"
  resources[lang] = { ...resources[lang], [ns]: translations };
  if (!namespaces.includes(ns)) namespaces.push(ns);
}

i18n.use(initReactI18next).init({
  resources,
  // Starter default. Once your app has a settings flow, read the user's language
  // from the config command (see core/services/config.rs) and call i18n.changeLanguage.
  lng: "en",
  fallbackLng: "en",
  ns: namespaces,
  defaultNS: "welcome",
  interpolation: {
    escapeValue: false,
  },
});

export default i18n;
