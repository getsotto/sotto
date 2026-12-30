import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { helpLanguages, type HelpLanguage, type Locale } from "../src/seo/help";
import { areas, labels, type Area } from "./labels";

// Line references describe this exact checkout. Changing the pin requires
// checking the cited ranges again, even when the current file still exists.
export const sourceBase = "https://github.com/getsotto/sotto/blob/28d91039ca4fed958ecf0ebb9d35fe8cae76c82e/";
export const directory = dirname(fileURLToPath(import.meta.url));

type Copy = [title: string, answer: string, action: string, check: string];
export interface Topic {
  slug: string;
  source: string;
  example: string;
  copy: Record<Locale, Copy>;
}

export interface Section {
  area: Area;
  topics: Topic[];
}

export interface HelpPage {
  language: HelpLanguage;
  section?: Section;
  topic?: Topic;
}

export function helpSlug({ language, section, topic }: HelpPage): string {
  return [language.slug, section?.area, topic?.slug].filter(Boolean).join("-");
}

export function heading({ language, section, topic }: HelpPage): [string, string] {
  const { tag } = language;
  const ui = labels[tag];
  if (topic) return [topic.copy[tag][0], topic.copy[tag][1]];
  if (section) return ui.sections[section.area];
  return [ui.home, ui.intro];
}

function nonEmpty(value: unknown): value is string {
  return typeof value === "string" && Boolean(value.trim()) && !value.includes("\0");
}

function copy(value: unknown, location: string): Copy {
  if (!Array.isArray(value) || value.length !== 4 || !value.every(nonEmpty)
      || value.some((line) => line.includes("\n") || line.includes("**") || line.split("`").length % 2 === 0)) {
    throw new Error(`Incomplete help copy in ${location}`);
  }
  return [value[0], value[1], value[2], value[3]];
}

// Word order and repetition vary by language. A translated flag, file name
// or UI label would make an otherwise correct instruction hard to follow.
function literals(text: Copy): string[] {
  return [...new Set(text.join(" ").match(/`[^`]+`/g) ?? [])].sort();
}

function record(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function validSource(source: string): boolean {
  const match = /^([a-zA-Z0-9_./-]+)#L([1-9]\d*)-L([1-9]\d*)$/.exec(source);
  return Boolean(match && Number(match[2]) <= Number(match[3])
    && match[1].split("/").every((part) => part && part !== "." && part !== ".."));
}

function readContent(name: string): unknown {
  return JSON.parse(readFileSync(join(directory, "content", name), "utf8"));
}

// A missing article or stale translation key must fail the build. Serving the
// English text at another locale's canonical URL would mislead readers.
export function readSection(area: Area, read = readContent): Section {
  const originals = read(`${area}.json`);
  if (!Array.isArray(originals) || !originals.length) throw new Error(`Empty section: ${area}`);
  const editions = new Map<Locale, Record<string, unknown>>();
  for (const { tag } of helpLanguages) {
    if (tag === "en") continue;
    const filename = `${area}.${tag}.json`;
    const translation = read(filename);
    if (!record(translation) || Object.keys(translation).length !== originals.length) {
      throw new Error(`Mismatched translation keys in ${filename}`);
    }
    editions.set(tag, translation);
  }

  const slugs = new Set<string>();
  const topics = originals.map((row): Topic => {
    if (!record(row) || !nonEmpty(row.slug) || !/^[a-z0-9]+(?:-[a-z0-9]+)*$/.test(row.slug)
        || slugs.has(row.slug)) throw new Error(`Duplicate or invalid help slug in ${area}`);
    const { slug, source, example } = row;
    slugs.add(slug);
    if (!nonEmpty(source) || !validSource(source) || !nonEmpty(example) || example.includes("```")) {
      throw new Error(`Invalid source or example for ${area}/${slug}`);
    }
    const en = copy(row.en, `${area}/${slug}`);
    const translations: Partial<Record<Locale, Copy>> = { en };
    const original = literals(en);
    for (const [tag, edition] of editions) {
      const translated = copy(edition[slug], `${area}/${slug} (${tag})`);
      if (translated.some((text, i) => i > 0 && text === en[i])) {
        throw new Error(`Untranslated paragraph in ${area}/${slug} (${tag})`);
      }
      const terms = literals(translated);
      if (terms.length !== original.length || terms.some((term, i) => term !== original[i])) {
        throw new Error(`Changed code literal in ${area}/${slug} (${tag})`);
      }
      translations[tag] = translated;
    }
    return { slug, source, example, copy: translations as Record<Locale, Copy> };
  });
  return { area, topics };
}

export function loadHelp() {
  const sections = areas.map((area) => readSection(area));
  const pages = new Map<string, HelpPage>();
  const add = (page: HelpPage) => {
    const slug = helpSlug(page);
    if (pages.has(slug)) throw new Error(`Duplicate help path: ${slug}`);
    pages.set(slug, page);
  };
  for (const language of helpLanguages) {
    add({ language });
    for (const section of sections) {
      add({ language, section });
      for (const topic of section.topics) add({ language, section, topic });
    }
  }
  return { sections, pages };
}

export type Catalogue = ReturnType<typeof loadHelp>;
