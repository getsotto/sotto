// Guide page HTML, structured data, and AI-crawler Markdown outputs:
// the single renderer for guide routes (`/<slug>`), `/<slug>.md`, `/index.md`,
// `/llms.txt`, `/llms-full.txt`, and JSON-LD `@graph` blocks.
//
// React (`SeoPage`) and the build (`seoPrerenderPlugin`) both call
// `snapshotFor`, so the prerendered copy and the interactive page are the
// same string by construction.
//
// The content below is authored constants from `pages.ts`, never user input,
// so building HTML by string concatenation is safe. Everything is escaped on
// the way out regardless.
//
import { helpLanguages } from "./help";
import {
  guidePages,
  landingFaqs,
  landingSpecs,
  landingUpdated,
  type SeoComparison,
  type SeoFact,
  type SeoPageData,
  type SeoTerminalLine,
} from "./pages";

export const SITE_TITLE = "Sotto - Open-Source Encrypted Secret Manager for Developers";
export const SITE_DESCRIPTION =
  "Sotto (getsotto) is an open-source, zero-knowledge secret manager for developer teams. Sync .env files, inject CLI secrets, self-host, or send one-time links.";

export function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function isSafeHref(href: string): boolean {
  return (
    href.startsWith("https://") ||
    href.startsWith("http://") ||
    href.startsWith("/") ||
    href.startsWith("#")
  );
}

// Prose fields: escaped, with safe `[label](url)` links promoted to <a> and
// `backticks` promoted to <code>. Links are matched before backticks so
// backticks inside link labels still render as code, while unsafe schemes stay
// literal escaped text.
export function inlineHtml(text: string): string {
  const linkPattern = /\[([^\]]+)\]\(([^)\s]+)\)/g;
  let result = "";
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  while ((match = linkPattern.exec(text)) !== null) {
    const [full, label, href] = match;
    result += renderCodeOnly(text.slice(lastIndex, match.index));
    if (isSafeHref(href)) {
      result += `<a href="${escapeHtml(href)}">${renderCodeOnly(label)}</a>`;
    } else {
      result += renderCodeOnly(full);
    }
    lastIndex = match.index + full.length;
  }
  result += renderCodeOnly(text.slice(lastIndex));
  return result;
}

export function renderCodeOnly(text: string): string {
  return escapeHtml(text).replace(/`([^`]+)`/g, "<code>$1</code>");
}

// Strip inline markup (`code` and `[label](url)`) for JSON-LD plain text.
export function plainText(text: string): string {
  return text
    .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, "$1")
    .replace(/`/g, "");
}

// Resolve root-relative `[label](/path)` links to absolute URLs for standalone
// Markdown outputs (`/llms-full.txt`, `/<slug>.md`, `/index.md`).
function resolveMarkdownLinks(text: string, origin: string): string {
  return text.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (full, label: string, href: string) => {
    if (href.startsWith("/")) {
      return `[${label}](${origin}${href})`;
    }
    if (href.startsWith("#")) {
      return `[${label}](${origin}/${href})`;
    }
    return full;
  });
}

function escapeMarkdownCell(text: string): string {
  return text.replace(/\|/g, "\\|").replace(/\n/g, " ");
}

function jsonLdScript(data: unknown): string {
  // `<` is escaped so that no answer can close the script element early.
  return `<script type="application/ld+json">${JSON.stringify(data).replace(/</g, "\\u003c")}</script>`;
}

// Identify commands separately from output without including the prompt in copied text.
const TERMINAL_PROMPT = '<span class="dim prompt" role="img" aria-label="Shell command"></span>';

function terminalHtml(lines: SeoTerminalLine[]): string {
  const rendered = lines.map((line) => {
    const text = escapeHtml(line.text);
    switch (line.kind) {
      case "cmd":
        return `${TERMINAL_PROMPT}${text}`;
      case "dim":
        return `<span class="dim">${text}</span>`;
      case "value":
        return `<span class="value">${text}</span>`;
    }
  });
  return `<pre class="term"><code>${rendered.join("\n")}</code></pre>`;
}

function terminalMarkdown(lines: SeoTerminalLine[]): string {
  return lines
    .map((line) => (line.kind === "cmd" ? `$ ${line.text}` : line.text))
    .join("\n");
}

export function factsHtml(facts: SeoFact[]): string {
  const rows = facts
    .map(
      (fact) =>
        `<div><dt>${escapeHtml(fact.label)}</dt><dd>${inlineHtml(fact.value)}</dd></div>`,
    )
    .join("");
  return `<dl class="facts">${rows}</dl>`;
}

function comparisonHtml(comparison: SeoComparison): string {
  const headCells = comparison.columns
    .map((col) => `<th scope="col">${escapeHtml(col)}</th>`)
    .join("");
  const bodyRows = comparison.rows
    .map((row) => {
      const cells = row
        .map((cell, index) =>
          index === 0
            ? `<th scope="row">${inlineHtml(cell)}</th>`
            : `<td>${inlineHtml(cell)}</td>`,
        )
        .join("");
      return `<tr>${cells}</tr>`;
    })
    .join("");
  const intro = comparison.intro ? `<p class="muted">${inlineHtml(comparison.intro)}</p>` : "";
  return `<section class="comparison"><h2>${escapeHtml(comparison.title)}</h2>${intro}<div class="table-wrap"><table><thead><tr>${headCells}</tr></thead><tbody>${bodyRows}</tbody></table></div></section>`;
}

function comparisonMarkdown(comparison: SeoComparison, origin: string): string {
  const header = `| ${comparison.columns.map(escapeMarkdownCell).join(" | ")} |`;
  const sep = `| ${comparison.columns.map(() => "---").join(" | ")} |`;
  const rows = comparison.rows.map(
    (row) =>
      `| ${row.map((cell) => escapeMarkdownCell(resolveMarkdownLinks(cell, origin))).join(" | ")} |`,
  );
  const intro = comparison.intro ? `\n${resolveMarkdownLinks(comparison.intro, origin)}\n` : "";
  return `## ${comparison.title}\n${intro}\n${header}\n${sep}\n${rows.join("\n")}`;
}

// A single directory keeps every guide one click from home. In the guides
// themselves, related tasks are linked where the reader needs them.
export function guideDirectoryHtml(): string {
  const topics = new Set(guidePages.map((page) => page.topic));
  return Array.from(topics, (topic) => {
    const links = guidePages
      .filter((page) => page.topic === topic)
      .map((page) => `<li><a href="/${escapeHtml(page.slug)}">${escapeHtml(page.navLabel)}</a></li>`)
      .join("");
    return `<div><h3>${escapeHtml(topic)}</h3><ul>${links}</ul></div>`;
  }).join("");
}

function footerHtml(): string {
  return `<footer><nav aria-label="Guides"><a href="/#guides">All developer guides</a><a href="/help">Help centre</a><a href="/#pricing">Pricing</a><a href="https://github.com/getsotto/sotto">GitHub</a></nav><p class="muted">Sotto is an open-source secret manager for developers. Apache-2.0.</p></footer>`;
}

// The readable name of a cited source is the name of the document the URL
// points at: the last path segment (THREAT-MODEL.md, SECURITY.md). A URL
// without a file-like last segment keeps the URL itself as its name.
function citationName(url: string): string {
  const last = url
    .split(/[?#]/)[0]
    .replace(/\/+$/, "")
    .split("/")
    .pop();
  return last && last.includes(".") ? last : url;
}

function sourcesHtml(page: SeoPageData): string {
  if (!page.citations || page.citations.length === 0) return "";
  const items = page.citations
    .map((citation) => `<li><a href="${escapeHtml(citation)}">${escapeHtml(citationName(citation))}</a></li>`)
    .join("");
  return `<section><h2>Primary sources</h2><ul>${items}</ul></section>\n`;
}

// Stable anchor for a question, e.g. "What do I need?" -> "faq-what-do-i-need".
// Only [a-z0-9-] survives, so the id is safe to place in an attribute unescaped.
export function faqId(question: string): string {
  const slug = plainText(question)
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return `faq-${slug}`;
}

export function snapshotFor(page: SeoPageData): string {
  const quickFacts =
    page.quickFacts && page.quickFacts.length > 0
      ? `<section class="summary"><h2>Key facts</h2>${factsHtml(page.quickFacts)}</section>\n`
      : "";
  const steps = page.steps
    .map((step) => `<li><strong>${inlineHtml(step.head)}</strong> ${inlineHtml(step.body)}</li>`)
    .join("");
  const example = page.example
    ? `<section><h2>${escapeHtml(page.example.title)}</h2><pre class="term"><code>${escapeHtml(page.example.code)}</code></pre><p>${inlineHtml(page.example.note)}</p></section>\n`
    : "";
  const updated = page.updated
    ? `<p class="muted updated">Updated <time datetime="${escapeHtml(page.updated)}">${escapeHtml(page.updated)}</time></p>`
    : "";
  const comparison = page.comparison ? `${comparisonHtml(page.comparison)}\n` : "";
  const faqs = page.faqs
    .map((faq, index) => {
      const id = faqId(faq.q);
      return `<details id="${id}"${index === 0 ? " open" : ""}><summary>${escapeHtml(faq.q)}</summary><p>${inlineHtml(faq.a)}</p><p class="permalink"><a href="#${id}">Link to this question</a></p></details>`;
    })
    .join("");
  return `<main class="seo">
<header class="mast"><a class="wordmark" href="/">Sotto</a><nav class="site" aria-label="Site"><a href="/#how">How it works</a><a href="/#pricing">Pricing</a><a href="https://github.com/getsotto/sotto">GitHub</a><a href="/app">Log in</a></nav></header>
<nav class="breadcrumb" aria-label="Breadcrumb"><a href="/">Sotto</a><span aria-hidden="true">/</span><span aria-current="page">${escapeHtml(page.navLabel)}</span></nav>
<section class="plain"><h1>${escapeHtml(page.h1)}</h1>${updated}<p class="lead">${inlineHtml(page.lead)}</p><div class="cta-row"><a class="btn primary" href="/#install">Get Sotto</a><a class="btn ghost" href="${escapeHtml(page.ctaSecondary.href)}">${escapeHtml(page.ctaSecondary.label)}</a></div></section>
${quickFacts}<section><h2>${escapeHtml(page.stepsTitle)}</h2><ol class="steps">${steps}</ol>${terminalHtml(page.terminal)}</section>
${comparison}${example}<section><h2>Questions, answered</h2>${faqs}</section>
<section><h2>${escapeHtml(page.closingTitle)}</h2><p>${inlineHtml(page.closingBody)}</p><div class="cta-row"><a class="btn primary" href="/#install">Get Sotto</a></div></section>
${sourcesHtml(page)}${footerHtml()}
</main>`;
}

// FAQ structured data for the guide page head. Plain text answers - backticks
// and markdown links are markup for the visible page, not for the data block.
export function faqJsonLd(page: SeoPageData): string {
  return jsonLdScript({
    "@context": "https://schema.org",
    "@type": "FAQPage",
    mainEntity: page.faqs.map((faq) => ({
      "@type": "Question",
      name: plainText(faq.q),
      acceptedAnswer: { "@type": "Answer", text: plainText(faq.a) },
    })),
  });
}

function orgNode(origin: string) {
  return {
    "@type": "Organization",
    "@id": `${origin}/#org`,
    name: "Sotto",
    alternateName: ["getsotto", "Sotto Secret Manager"],
    url: `${origin}/`,
    description:
      "Makers of Sotto (getsotto), an open-source, zero-knowledge secret manager for developer teams.",
    logo: {
      "@type": "ImageObject",
      url: `${origin}/icon-512.png`,
      width: 512,
      height: 512,
    },
    knowsAbout: [
      "Zero-Knowledge Cryptography",
      "Secret Management",
      "End-to-End Encryption",
      "XChaCha20-Poly1305",
      "X25519",
      "Argon2id",
      "WebAssembly",
      "Model Context Protocol (MCP)",
      "DevSecOps",
      "Self-Hosted Software",
    ],
    contactPoint: {
      "@type": "ContactPoint",
      contactType: "security",
      email: "security@getsotto.dev",
      url: "https://github.com/getsotto/sotto/security/advisories/new",
    },
    sameAs: [
      "https://github.com/getsotto",
      "https://github.com/getsotto/sotto",
      "https://github.com/getsotto/homebrew-tap",
      "https://github.com/getsotto/sotto-action",
      "https://github.com/getsotto/sotto-example",
    ],
  };
}

function websiteNode(origin: string) {
  return {
    "@type": "WebSite",
    "@id": `${origin}/#website`,
    url: `${origin}/`,
    name: "Sotto",
    alternateName: ["getsotto", "getsotto.co.uk", "Sotto Secret Manager"],
    description: SITE_DESCRIPTION,
    inLanguage: "en",
    publisher: { "@id": `${origin}/#org` },
  };
}

function softwareNode(origin: string, version: string, cloudPricingVisible: boolean) {
  const freeOffer = {
    "@type": "Offer",
    name: "Local and self-hosted",
    price: "0",
    priceCurrency: "GBP",
    availability: "https://schema.org/InStock",
  };
  const offers = cloudPricingVisible
    ? [
        freeOffer,
        {
          "@type": "Offer",
          name: "Sotto Cloud (Monthly)",
          price: "2.99",
          priceCurrency: "GBP",
          availability: "https://schema.org/InStock",
          priceSpecification: {
            "@type": "UnitPriceSpecification",
            price: "2.99",
            priceCurrency: "GBP",
            unitCode: "MON",
          },
        },
        {
          "@type": "Offer",
          name: "Sotto Cloud (Annual)",
          price: "29.99",
          priceCurrency: "GBP",
          availability: "https://schema.org/InStock",
          priceSpecification: {
            "@type": "UnitPriceSpecification",
            price: "29.99",
            priceCurrency: "GBP",
            unitCode: "ANN",
          },
        },
      ]
    : freeOffer;

  return {
    "@type": ["SoftwareApplication", "SoftwareSourceCode"],
    "@id": `${origin}/#software`,
    name: "Sotto",
    alternateName: ["getsotto", "Sotto CLI", "Sotto Secret Manager"],
    url: `${origin}/`,
    codeRepository: "https://github.com/getsotto/sotto",
    programmingLanguage: ["Rust", "TypeScript", "WebAssembly"],
    description: SITE_DESCRIPTION,
    applicationCategory: "DeveloperApplication",
    applicationSubCategory: "Secret Manager",
    operatingSystem: ["macOS", "Linux", "Windows", "Web"],
    softwareVersion: version,
    license: "https://www.apache.org/licenses/LICENSE-2.0",
    isAccessibleForFree: true,
    downloadUrl: "https://github.com/getsotto/sotto/releases",
    installUrl: `${origin}/#install`,
    releaseNotes: "https://github.com/getsotto/sotto/releases",
    softwareHelp: `${origin}/help`,
    sameAs: ["https://github.com/getsotto/sotto"],
    image: `${origin}/og-image.png`,
    keywords:
      "secret manager, secrets manager, open-source secret manager, CLI secret manager, zero-knowledge secret manager, encrypted secret manager, self-hosted secret manager, dotenv alternative, .env manager, one-time secret links, mcp secret manager, ai agent secrets, sotto, getsotto",
    featureList: [
      "Client-side XChaCha20-Poly1305 encryption and Argon2id key derivation",
      "Single Rust crypto core shared across native CLI and browser WebAssembly vault",
      "Import, diff, sync, and inject .env files and secrets with sotto run",
      "Team organisations with X25519 cryptographic environment grants and key rotation",
      "Scoped, expiring machine tokens (SOTTO_TOKEN) and GitHub Actions integration",
      "Local MCP server (sotto mcp) for approval-gated AI coding agent task workflows",
      "View-limited secret links with an optional passphrase",
      "Self-hostable Apache-2.0 server via Docker Compose with optional Sotto Access OIDC integration",
    ],
    offers,
    publisher: { "@id": `${origin}/#org` },
  };
}

export function landingJsonLd(
  origin: string,
  version: string,
  cloudPricingVisible: boolean,
  lastmod: string = landingUpdated,
): string {
  const webPage: Record<string, unknown> = {
    "@type": "WebPage",
    "@id": `${origin}/#webpage`,
    url: `${origin}/`,
    name: SITE_TITLE,
    description: SITE_DESCRIPTION,
    inLanguage: "en",
    isPartOf: { "@id": `${origin}/#website` },
    about: { "@id": `${origin}/#software` },
    speakable: {
      "@type": "SpeakableSpecification",
      cssSelector: ["main.landing .hero h1", "main.landing .hero p.lead", "main.landing #facts", "main.landing #faq"],
    },
  };
  if (lastmod) {
    webPage.dateModified = lastmod;
  }

  return jsonLdScript({
    "@context": "https://schema.org",
    "@graph": [
      websiteNode(origin),
      orgNode(origin),
      softwareNode(origin, version, cloudPricingVisible),
      webPage,
      {
        "@type": "FAQPage",
        "@id": `${origin}/#faq`,
        mainEntity: landingFaqs.map((faq) => ({
          "@type": "Question",
          name: plainText(faq.q),
          acceptedAnswer: { "@type": "Answer", text: plainText(faq.a) },
        })),
      },
    ],
  });
}

export function guideJsonLd(page: SeoPageData, origin: string, lastmod = page.updated): string {
  const url = `${origin}/${page.slug}`;
  const article: Record<string, unknown> = {
    "@type": "TechArticle",
    "@id": `${url}#article`,
    headline: plainText(page.h1),
    name: plainText(page.tabTitle),
    description: plainText(page.description),
    keywords: page.keywords.join(", "),
    url,
    inLanguage: "en",
    image: `${origin}/og-image.png`,
    mainEntityOfPage: { "@type": "WebPage", "@id": url },
    author: { "@id": `${origin}/#org` },
    publisher: { "@id": `${origin}/#org` },
    about: { "@id": `${origin}/#software` },
    speakable: {
      "@type": "SpeakableSpecification",
      cssSelector: ["main.seo h1", "main.seo p.lead", "main.seo section.summary"],
    },
  };
  if (lastmod) {
    article.dateModified = lastmod;
  }
  if (page.citations && page.citations.length > 0) {
    article.citation = page.citations;
  }

  return jsonLdScript({
    "@context": "https://schema.org",
    "@graph": [
      websiteNode(origin),
      orgNode(origin),
      article,
      {
        "@type": "BreadcrumbList",
        "@id": `${url}#breadcrumb`,
        itemListElement: [
          {
            "@type": "ListItem",
            position: 1,
            name: "Sotto",
            item: `${origin}/`,
          },
          {
            "@type": "ListItem",
            position: 2,
            name: page.navLabel,
            item: url,
          },
        ],
      },
      {
        "@type": "HowTo",
        "@id": `${url}#howto`,
        name: plainText(page.stepsTitle),
        description: plainText(page.description),
        step: page.steps.map((step, index) => ({
          "@type": "HowToStep",
          position: index + 1,
          name: plainText(step.head),
          text: plainText(step.body),
        })),
      },
      {
        "@type": "FAQPage",
        "@id": `${url}#faq`,
        mainEntity: page.faqs.map((faq) => ({
          "@type": "Question",
          name: plainText(faq.q),
          acceptedAnswer: { "@type": "Answer", text: plainText(faq.a) },
        })),
      },
    ],
  });
}

export function guideMarkdown(page: SeoPageData, origin: string): string {
  const url = `${origin}/${page.slug}`;
  const parts: string[] = [
    `# ${page.h1}`,
    "",
    `> ${page.description}`,
    "",
    `- Canonical URL: ${url}`,
    ...(page.updated ? [`- Updated: ${page.updated}`] : []),
    `- Markdown URL: ${url}.md`,
    `- Full corpus: ${origin}/llms-full.txt`,
    "",
    resolveMarkdownLinks(page.lead, origin),
  ];

  if (page.quickFacts && page.quickFacts.length > 0) {
    parts.push("", "## Key facts", "");
    for (const fact of page.quickFacts) {
      parts.push(`- **${fact.label}:** ${resolveMarkdownLinks(fact.value, origin)}`);
    }
  }

  parts.push("", `## ${page.stepsTitle}`, "");
  page.steps.forEach((step, index) => {
    parts.push(`${index + 1}. **${step.head}** ${resolveMarkdownLinks(step.body, origin)}`);
  });

  if (page.comparison) {
    parts.push("", comparisonMarkdown(page.comparison, origin));
  }

  parts.push("", "```console", terminalMarkdown(page.terminal), "```");

  if (page.example) {
    const { title, language, code, note } = page.example;
    parts.push("", `## ${title}`, "", "```" + language, code, "```", "", resolveMarkdownLinks(note, origin));
  }

  parts.push("", "## Questions, answered", "");
  for (const faq of page.faqs) {
    parts.push(`### ${faq.q}`, "", resolveMarkdownLinks(faq.a, origin), "");
  }

  parts.push(`## ${page.closingTitle}`, "", resolveMarkdownLinks(page.closingBody, origin));

  if (page.citations && page.citations.length > 0) {
    parts.push("", "## Primary sources", "");
    for (const citation of page.citations) {
      parts.push(`- ${citation}`);
    }
  }

  return `${parts.join("\n").trimEnd()}\n`;
}

export function landingMarkdown(
  origin: string,
  version: string,
  cloudPricingVisible: boolean,
): string {
  const specs = landingSpecs
    .map((spec) => `- **${spec.label}:** ${resolveMarkdownLinks(spec.value, origin)}`)
    .join("\n");
  const pricing = cloudPricingVisible
    ? [
        "- **Local and self-hosted:** Free (Apache-2.0, no plan limits, share links free for recipients).",
        "- **Sotto Cloud:** £2.99 / person / month or £29.99 / person / year (founding offer for the first 100 named paid seats: £1.99/mo for 12 months then £2.99, or £19.99 first year then £29.99). No trial, no SLA. Free one-time links: 3 active links per account, 1 view each, 7-day expiry.",
      ].join("\n")
    : [
        "- **Local and self-hosted:** Free (Apache-2.0, no plan limits, share links free for recipients).",
        `- **Sotto Cloud:** Hosted availability and current billing options are shown after sign-in at ${origin}/cloud.`,
      ].join("\n");
  const faqs = landingFaqs
    .map((faq) => `### ${faq.q}\n\n${resolveMarkdownLinks(faq.a, origin)}`)
    .join("\n\n");
  const guides = guidePages
    .map((page) => `- [${page.navLabel}](${origin}/${page.slug}) ([Markdown](${origin}/${page.slug}.md)): ${page.description}`)
    .join("\n");

  return `# Sotto (getsotto) - Open-Source Zero-Knowledge Secret Manager

> ${SITE_DESCRIPTION}

- Canonical URL: ${origin}/
- Version: ${version}
- Updated: ${landingUpdated}
- Complete AI documentation bundle: ${origin}/llms-full.txt
- Repository: https://github.com/getsotto/sotto

## At a glance

${specs}

## How it works

1. **Encrypt locally.** Your master password and Secret Key protect your local identity. Each environment has its own vault key.
2. **Sync ciphertext.** The server stores encrypted snapshots and metadata such as account identities and environment revisions. Secret names and values stay encrypted.
3. **Decrypt on your devices.** One Rust crypto core (\`sotto-core\`) runs natively in the CLI and in the browser through WebAssembly, with golden vectors in CI proving both produce identical bytes.

An environment grant seals its key to a teammate’s X25519 public key. Revoking access cannot erase a value they have already copied.

## Trust and security status

Sotto is pre-1.0 and has **not had a third-party cryptographic audit** yet. Recommended for development, staging, CI, and homelab secrets today; keep critical production secrets in an audited system until the audit is complete.

- Published threat model with explicit non-goals: https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md
- Security model and Sigstore verification procedure: https://github.com/getsotto/sotto/blob/main/SECURITY.md
- Native and WASM golden vectors in CI, \`cargo-fuzz\` codec fuzzers, and Kani parser proofs.
- Server telemetry is four anonymous fields, opt-out (\`SOTTO_TELEMETRY=off\`), pinned by a unit test.

## Pricing and ways to run

${pricing}

## Quick start

\`\`\`sh
# Install on macOS / Linux
curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh

# Install on Windows (PowerShell)
irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex

sotto init                   # create your identity; SAVE the Emergency Kit
sotto set DATABASE_URL       # hidden prompt; encrypted before it touches disk
sotto import .env            # optional: pull in an existing file, still encrypted locally
sotto run -- npm start       # inject secrets into any command
sotto login && sotto push    # optional: sync ciphertext via getsotto.co.uk
sotto share DATABASE_URL     # choose link limits for one secret
\`\`\`

## Frequently asked questions

${faqs}

## Guides

${guides}

${helpDirectory(origin)}
`;
}

function helpDirectory(origin: string): string {
  const links = helpLanguages.map(({ slug, name }) =>
    `- [${name}](${origin}/${slug}) ([Markdown](${origin}/${slug}.md))`,
  );
  return `## Sotto help centre

Find worked examples, troubleshooting steps and links to the source for each answer.

${links.join("\n")}`;
}

export function llmsTxt(origin: string, version?: string): string {
  const versionLine = version ? `- Current version: ${version}\n` : "";
  const guides = guidePages
    .map(
      (page) =>
        `- [${page.navLabel}](${origin}/${page.slug}) ([Markdown](${origin}/${page.slug}.md)): ${page.description}`,
    )
    .join("\n");
  return `# Sotto (getsotto)

> Sotto is an open-source, zero-knowledge secret manager for developer teams. The client encrypts secret names and values locally. The server stores encrypted snapshots and metadata including account identities and grants.

## Full documentation for AI assistants

- [Developer guides (llms-full.txt)](${origin}/llms-full.txt) covers product architecture, cryptography, the threat model, CLI commands, MCP workflows and the guide collection. The help centre links to individual answers.
- [Homepage in Markdown](${origin}/index.md): Clean Markdown rendering of the homepage, technical specifications, and FAQs.

## Summary

- Official website: ${origin}/
- Brand and aliases: Sotto, getsotto, getsotto.co.uk, Sotto CLI, Sotto Secret Manager
${versionLine}- GitHub organisation: https://github.com/getsotto
- Primary repository: https://github.com/getsotto/sotto
- Licence: Apache-2.0
- Platforms: macOS (Apple Silicon & Intel), Linux (x86_64 & ARM64), Windows (x86_64), and browser WebAssembly vault
- Cryptography: Single Rust crypto core (Argon2id KDF + secret key, XChaCha20-Poly1305 AEAD with AAD, X25519 sealed-box team grants) shared across CLI and WebAssembly, verified by byte-for-byte golden vectors in CI, cargo-fuzz, and Kani parser proofs
- AI coding agents: Local stdio MCP server (\`sotto mcp\`) exposing human-approved project tasks declared in \`sotto.tasks.toml\` and returning a task outcome. The approved program can read the values and have side effects
- Security note: Sotto is pre-1.0 and has not yet undergone a third-party cryptographic audit. Recommended for development and staging secrets until audited.

## Ways to run Sotto

- Local: Free, offline-first CLI with an encrypted vault on your machine. No account and no server required.
- Self-hosted: Free Apache-2.0 sync server via Docker Compose (server, Postgres, Caddy) with no plan limits and optional Sotto Access OIDC integration.
- Sotto Cloud: Managed sync service at ${origin}/.

## Core CLI commands

- \`sotto init\` - initialise identity and project (prints one-time Emergency Kit)
- \`sotto set KEY\` - store a secret via hidden prompt or \`--stdin\`
- \`sotto import .env\` - import an existing .env file into the encrypted vault
- \`sotto run -- <cmd>\` - inject environment secrets directly into a child process
- \`sotto login && sotto push\` / \`sotto pull\` - sync encrypted snapshots across devices and teammates
- \`sotto share KEY\` - create a link with configurable view and lifetime limits where supported
- \`sotto env ls|use|diff|copy\` - manage dev, staging, and prod environments
- \`sotto token create --name <label> --expires-in-days <n>\` - issue scoped, expiring CI/CD machine tokens (\`SOTTO_TOKEN\`)
- \`sotto task validate|approve|approvals|run|revoke\` and \`sotto mcp\` - run approved local tasks for coding agents over MCP

## Guides

${guides}

${helpDirectory(origin)}

## Documentation

- [README](https://github.com/getsotto/sotto/blob/main/README.md)
- [Threat model](https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md)
- [Security policy](https://github.com/getsotto/sotto/blob/main/SECURITY.md)
- [Local agent task workflows (MCP)](https://github.com/getsotto/sotto/blob/main/AGENT-WORKFLOWS.md)
- [Self-hosting deployment runbook](https://github.com/getsotto/sotto/blob/main/deploy/README.md)
- [GitHub Action (getsotto/sotto-action)](https://github.com/getsotto/sotto-action)
- [Homebrew tap (getsotto/homebrew-tap)](https://github.com/getsotto/homebrew-tap)
`;
}

export function llmsFullTxt(
  origin: string,
  version: string,
  cloudPricingVisible: boolean,
): string {
  const guidesBody = guidePages
    .map((page) => `---\n\n${guideMarkdown(page, origin).trimEnd()}`)
    .join("\n\n");

  return `${landingMarkdown(origin, version, cloudPricingVisible).trimEnd()}

---

## Cryptographic architecture and key hierarchy

- **Master key:** Derived locally from \`Argon2id(password, salt)\` combined with a ~128-bit server-blind Secret Key (printed once in the Emergency Kit on \`sotto init\`). Neither leaves the client device.
- **Account keypair:** An X25519 keypair sealed under the master key.
- **Per-environment vault keys:** Each project environment (\`dev\`, \`staging\`, \`prod\`, or custom) has its own vault key sealed to each authorised member's or machine token's X25519 public key.
- **Per-secret data keys:** Each secret's name and value are encrypted with XChaCha20-Poly1305 AEAD bound to associated data (AAD: environment, secret, version, field).
- **Member removal and revocation:** Revoking a grant stops future authorised reads. Rotate credentials at their provider if someone may already have copied them.
- **Shared implementation:** All cryptography lives in the \`sotto-core\` Rust crate and compiles to both the native CLI binary and \`sotto-wasm\` for the browser vault at \`/app\`. Cross-implementation CI tests verify native-produced vectors decrypt identically in WebAssembly.

## Threat model and explicit non-goals

- **What the server stores:** Versioned ciphertext plus metadata (OAuth identity/email, sharing and grant graph, approximate secret sizes, timestamps, per-environment revisions). Plaintext secret names and values are never sent to the server.
- **High-assurance vs convenience surfaces:** The native CLI (Sigstore-signed releases, OS keychain, minimal \`cargo-deny\`-checked deps) is the high-assurance surface. The browser vault (\`/app\`) is hardened with strict CSP, SRI, \`httpOnly\` cookies, and in-memory keys, but is re-fetched from the server on each load and is documented as weaker than the CLI by construction.
- **Explicit non-goals:** Sotto does not protect an already-compromised unlocked device, recall plaintext already cached by a removed member, hide sharing metadata from the server, or claim key transparency or a third-party audit yet.

## Complete guide corpus

${guidesBody}
`;
}
