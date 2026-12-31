import { helpLanguages, type HelpLanguage, type Locale } from "../src/seo/help";
import { guidePages } from "../src/seo/pages";
import { escapeHtml as esc, plainText, renderCodeOnly as inline } from "../src/seo/snapshot";
import { searchScript, stylesheet } from "./assets";
import { heading, helpSlug, sourceBase, type HelpPage, type Section, type Topic } from "./catalogue";
import { guides, labels } from "./labels";

const ogLocales: Record<Locale, string> = {
  en: "en_GB", de: "de_DE", es: "es_ES", fr: "fr_FR", "pt-BR": "pt_BR",
};

function breadcrumbs(page: HelpPage) {
  const { language, section } = page;
  const trail = [{ path: "/", title: "Sotto" }];
  if (section) trail.push({ path: "/" + language.slug, title: labels[language.tag].home });
  if (section && page.topic) {
    trail.push({ path: "/" + helpSlug({ language, section }), title: labels[language.tag].sections[section.area][0] });
  }
  return trail;
}

function structuredData(page: HelpPage, origin: string, title: string, description: string) {
  const { language, topic } = page;
  const path = "/" + helpSlug(page);
  const url = origin + path;
  const org = { "@type": "Organization", "@id": origin + "/#org", name: "Sotto", url: origin + "/" };
  const trail = [...breadcrumbs(page), { path, title }];
  const schema = {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": topic ? "TechArticle" : "CollectionPage",
        "@id": url + (topic ? "#article" : "#collection"),
        url, name: title, description, inLanguage: language.tag,
        image: origin + "/og-image.png",
        isPartOf: { "@id": origin + "/#website" },
        about: { "@id": origin + "/#software" },
        publisher: org,
        ...(topic ? {
          headline: title, author: org, citation: sourceBase + topic.source,
          mainEntityOfPage: { "@type": "WebPage", "@id": url },
        } : { breadcrumb: { "@id": url + "#breadcrumb" } }),
      },
      {
        "@type": "BreadcrumbList", "@id": url + "#breadcrumb",
        itemListElement: trail.map((entry, i) => ({
          "@type": "ListItem", position: i + 1, name: entry.title, item: origin + entry.path,
        })),
      },
    ],
  };
  return JSON.stringify(schema).replace(/</g, "\\u003c");
}

function head(page: HelpPage, origin: string, policy: string) {
  const { language, topic } = page;
  const [title, description] = heading(page).map(plainText);
  const tabTitle = esc(title + " | Sotto");
  const url = origin + "/" + helpSlug(page);
  const alternate = (language: HelpLanguage, tag: Locale | "x-default") =>
    `<link rel="alternate" hreflang="${tag}" href="${origin}/${helpSlug({ ...page, language })}">`;
  const alternates = helpLanguages.map((language) => alternate(language, language.tag));
  alternates.push(alternate(helpLanguages[0], "x-default"));
  return `<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${esc(policy)}">
<title>${tabTitle}</title>
<meta name="description" content="${esc(description)}">
<meta name="robots" content="index, follow, max-snippet:-1, max-image-preview:large">
<link rel="canonical" href="${url}">
${alternates.join("\n")}
<link rel="alternate" type="text/markdown" href="${url}.md">
<meta property="og:type" content="${topic ? "article" : "website"}">
<meta property="og:site_name" content="Sotto">
<meta property="og:title" content="${tabTitle}">
<meta property="og:description" content="${esc(description)}">
<meta property="og:url" content="${url}">
<meta property="og:locale" content="${ogLocales[language.tag]}">
<meta property="og:image" content="${origin}/og-image.png">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="/${stylesheet.fileName}" integrity="${stylesheet.integrity}" crossorigin="anonymous">
${topic ? "" : `<script defer src="/${searchScript.fileName}" integrity="${searchScript.integrity}" crossorigin="anonymous"></script>`}
<script type="application/ld+json">${structuredData(page, origin, title, description)}</script>`;
}

function header(page: HelpPage) {
  const ui = labels[page.language.tag];
  const editions = helpLanguages.map((language) => {
    const current = language === page.language ? ' aria-current="page"' : "";
    return `<a lang="${language.tag}" hreflang="${language.tag}" href="/${helpSlug({ ...page, language })}"${current}>${language.name}</a>`;
  });
  const path = breadcrumbs(page).map(({ path, title }) => `<a href="${path}">${esc(title)}</a>`);
  const trail = `<nav class="path" aria-label="${ui.path}">${path.join('<span aria-hidden="true">/</span>')}</nav>`;
  return `<a class="skip" href="#content">${ui.skip}</a>
<header><a class="wordmark" href="/">Sotto</a>
<nav aria-label="${ui.languages}">${editions.join("\n")}</nav></header>
${page.section ? trail : ""}`;
}

function topicList(language: HelpLanguage, section: Section, expanded: boolean) {
  const { tag } = language;
  const rows = section.topics.map((topic) => {
    const [title, answer] = topic.copy[tag];
    const terms = [labels[tag].sections[section.area][0], topic.example, expanded ? "" : plainText(answer)];
    return `<li data-terms="${esc(terms.join(" "))}"><a href="/${helpSlug({ language, section, topic })}">${inline(title)}</a>${expanded ? `<p>${inline(answer)}</p>` : ""}</li>`;
  });
  return `<ul>${rows.join("\n")}</ul>`;
}

function contents(page: HelpPage, sections: Section[]) {
  const { language } = page;
  const ui = labels[language.tag];
  const filter = `<div data-filter role="search" hidden>
<label for="query">${ui.search}</label>
<input id="query" type="search" autocomplete="off" maxlength="120" placeholder="${esc(ui.hint)}">
<p role="status" data-matches="${ui.matches}" data-empty="${esc(ui.empty)}"></p>
</div>`;
  if (page.section) {
    return filter + `<div class="results" data-group>${topicList(language, page.section, true)}</div>`;
  }
  const groups = sections.map((section) => {
    const [heading, intro] = ui.sections[section.area];
    return `<section data-group>
<h2><a href="/${helpSlug({ language, section })}">${esc(heading)}</a></h2>
<p>${esc(intro)}</p>
<details><summary>${ui.browse} (<span data-count>${section.topics.length}</span>)</summary>
${topicList(language, section, false)}</details>
</section>`;
  });
  return filter + `<div class="directory">${groups.join("\n")}</div>`;
}

function related(language: HelpLanguage, section: Section, topic: Topic) {
  const index = section.topics.indexOf(topic);
  const start = Math.max(0, Math.min(index - 1, section.topics.length - 3));
  return section.topics.slice(start, start + 3).filter((other) => other !== topic)
    .map((other) => ({ title: other.copy[language.tag][0], slug: helpSlug({ language, section, topic: other }) }));
}

function article(language: HelpLanguage, section: Section, topic: Topic, intro: string) {
  const ui = labels[language.tag];
  const [, , action, check] = topic.copy[language.tag];
  const links = related(language, section, topic).map(({ slug, title }) => `<li><a href="/${slug}">${inline(title)}</a></li>`);
  return `<article>
${intro}
<h2>${ui.example}</h2>
<pre><code>${esc(topic.example)}</code></pre>
<p>${inline(action)}</p>
<h2>${ui.check}</h2>
<p>${inline(check)}</p>
<div class="source"><a href="${sourceBase + topic.source}">${ui.source} ↗</a>
<p>${ui.version}</p></div>
</article>
<aside><h2>${ui.related}</h2><ul>${links.join("")}</ul></aside>`;
}

function guideLink(page: HelpPage) {
  const { section } = page;
  if (!section) return `<a href="/#guides" hreflang="en">${labels[page.language.tag].guide}</a>`;
  const guide = guidePages.find((item) => item.slug === guides[section.area]);
  if (!guide) throw new Error(`Missing guide for ${section.area}`);
  return `<a href="/${guide.slug}" hreflang="en">${labels[page.language.tag].guide} · <span lang="en">${esc(guide.navLabel)}</span></a>`;
}

export function helpHtml(page: HelpPage, sections: Section[], origin: string, policy: string) {
  const { language, section, topic } = page;
  const [title, description] = heading(page);
  const intro = `<h1>${inline(title)}</h1>\n<p class="lead">${inline(description)}</p>`;
  return `<!doctype html>
<html lang="${language.tag}">
<head>
${head(page, origin, policy)}
</head>
<body${section ? ' class="reading"' : ""}>
${header(page)}
<main id="content">
${section && topic ? article(language, section, topic, intro) : intro + contents(page, sections)}
</main>
<footer>${guideLink(page)}<a href="/${helpSlug(page)}.md" type="text/markdown">Markdown</a></footer>
</body>
</html>
`;
}

// Keep angle-bracket placeholders literal in code spans. Elsewhere Markdown
// consumers may interpret angle brackets as embedded HTML.
function markdownProse(text: string) {
  return text.split(/(`[^`]+`)/g).map((part, i) =>
    i % 2 ? part : part.replace(/</g, "&lt;").replace(/>/g, "&gt;"),
  ).join("");
}

export function helpMarkdown(page: HelpPage, sections: Section[], origin: string) {
  const { language, section, topic } = page;
  const ui = labels[language.tag];
  const [title, description] = heading(page);
  const lines = ["# " + markdownProse(title), `Canonical URL: ${origin}/${helpSlug(page)}`, markdownProse(description)];
  const link = (label: string, slug: string) => `- [${markdownProse(label)}](${origin}/${slug}.md)`;
  if (section && topic) {
    const [, , action, check] = topic.copy[language.tag];
    lines.push("## " + ui.example, "```\n" + topic.example + "\n```", markdownProse(action),
      "## " + ui.check, markdownProse(check), `[${ui.source}](${sourceBase + topic.source}). ${ui.version}`,
      "## " + ui.related, related(language, section, topic).map((item) => link(item.title, item.slug)).join("\n"),
      link(ui.sections[section.area][0], helpSlug({ language, section })));
  } else {
    for (const group of section ? [section] : sections) {
      if (!section) lines.push(`## [${ui.sections[group.area][0]}](${origin}/${helpSlug({ language, section: group })}.md)`, ui.sections[group.area][1]);
      lines.push(group.topics.map((item) => {
        const [heading, answer] = item.copy[language.tag];
        const address = link(heading, helpSlug({ language, section: group, topic: item }));
        return section ? address + "\n  " + markdownProse(answer) : address;
      }).join("\n"));
    }
  }
  if (section) lines.push(link(ui.home, language.slug));
  return lines.join("\n\n") + "\n";
}
