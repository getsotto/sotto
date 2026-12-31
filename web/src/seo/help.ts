// The public directory and the build-time renderer share these paths. Article
// content stays in the build process, outside the application bundle.
export const helpLanguages = [
  { tag: "en", name: "English", slug: "help" },
  { tag: "de", name: "Deutsch", slug: "help-de" },
  { tag: "es", name: "Español", slug: "help-es" },
  { tag: "fr", name: "Français", slug: "help-fr" },
  { tag: "pt-BR", name: "Português (Brasil)", slug: "help-pt-br" },
] as const;

export type HelpLanguage = (typeof helpLanguages)[number];
export type Locale = HelpLanguage["tag"];
