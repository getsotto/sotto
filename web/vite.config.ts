import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import type { IncomingMessage, ServerResponse } from "node:http";
import { join } from "node:path";

import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

import pkg from "./package.json" with { type: "json" };
import { searchScript, stylesheet } from "./reference/assets";
import { loadHelp } from "./reference/catalogue";
import { helpHtml, helpMarkdown } from "./reference/render";
import { vaultDestination } from "./src/vaultDestination";
import { guidePages, landingFaqs, landingSpecs, landingUpdated, type SeoPageData } from "./src/seo/pages";
import {
  factsHtml,
  guideJsonLd,
  guideDirectoryHtml,
  guideMarkdown,
  inlineHtml,
  landingJsonLd,
  landingMarkdown,
  llmsFullTxt,
  llmsTxt,
  snapshotFor,
} from "./src/seo/snapshot";

const help = loadHelp();
const helpAssets = [stylesheet, searchScript];
// Help runs without the vault, WebAssembly or any network requests from scripts.
const helpPolicy = "default-src 'none'; style-src 'self'; img-src 'self'; script-src 'self'; base-uri 'none'";

// Strict Content-Security-Policy for the web client. `wasm-unsafe-eval` is required to instantiate
// WebAssembly; everything else is locked to same-origin with no inline scripts, no embedding, and
// no plugins. `connect-src` gains the API origin when network calls are introduced (PR4+).
const CSP = [
  "default-src 'self'",
  "script-src 'self' 'wasm-unsafe-eval'",
  "style-src 'self'",
  "img-src 'self'",
  "connect-src 'self'",
  "object-src 'none'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
].join("; ");

// Inject the CSP into the *production* HTML only - the dev server needs inline HMR + a WebSocket,
// which a strict policy would block. Production hosting will also set this as a real header (PR7).
function cspPlugin(): Plugin {
  return {
    name: "sotto-csp",
    apply: "build",
    transformIndexHtml(html) {
      return html.replace(
        "</head>",
        `    <meta http-equiv="Content-Security-Policy" content="${CSP}" />\n  </head>`,
      );
    },
  };
}

// Add Subresource Integrity to every emitted <script>/<link> so the browser verifies each asset's
// bytes against a pinned hash - a compromised host/CDN can't swap in tampered code undetected. Runs
// post-build, hashing the final bundle output. (Vite already adds `crossorigin` to module scripts.)
function sriPlugin(): Plugin {
  return {
    name: "sotto-sri",
    apply: "build",
    transformIndexHtml: {
      order: "post",
      handler(html, ctx) {
        const bundle = ctx.bundle;
        if (bundle === undefined) {
          return html;
        }
        return html.replace(
          /<(?:script|link)\b[^>]*\b(?:src|href)="([^"]+)"[^>]*>/g,
          (tag, url: string) => {
            if (tag.includes("integrity=")) {
              return tag;
            }
            const entry = bundle[url.replace(/^\//, "")];
            if (entry === undefined) {
              return tag;
            }
            const source = entry.type === "chunk" ? entry.code : entry.source;
            const hash = createHash("sha384").update(source).digest("base64");
            const crossorigin = tag.includes("crossorigin") ? "" : ' crossorigin="anonymous"';
            return tag.replace(/\s*\/?>$/, ` integrity="sha384-${hash}"${crossorigin}>`);
          },
        );
      },
    },
  };
}

/**
 * The footer's status link, for the snapshot, matching what `<Landing>` renders for the same
 * configuration.
 *
 * It has to be here as well as in the component, and the reason is the contract below rather
 * than the feature: with the variable set, a React footer carrying the link and a snapshot
 * without it show crawlers different copy from users, which is the cloaking that contract
 * forbids. Absent the variable both render nothing and agree, which is exactly why leaving this
 * out looked fine.
 *
 * The value is handed in from Vite's resolved client env rather than read from `process.env`,
 * because those are not the same thing: Vite loads `.env` files into `import.meta.env` without
 * touching `process.env`, so a deployment configuring this through a `.env` file would have got
 * the link in React and not in the snapshot. The resolved env is literally what becomes
 * `import.meta.env`, so the two cannot disagree about it.
 */
function statusLink(url: string | undefined): string {
  const trimmed = url?.trim();
  if (!trimmed) {
    return "";
  }
  const escaped = trimmed.replace(/&/g, "&amp;").replace(/"/g, "&quot;").replace(/</g, "&lt;");
  return `<a href="${escaped}">Status</a>`;
}

// Pre-rendered SEO snapshot of the landing page (`/`). The source index.html ships an
// otherwise empty `<div id="root">`, which leaves crawlers and no-JS visitors with nothing.
// This plugin inlines a static snapshot of `src/Landing.tsx` into that div at build time;
// React replaces it on load (`createRoot`), so interactive users see no difference. The
// snapshot MUST stay text-identical to what <Landing> renders for the same content -
// showing crawlers different copy than users is cloaking. Source of truth: src/Landing.tsx.
// Two deliberate exceptions: the copy button is disabled (no clipboard without JS) and the
// community stats paragraph is omitted (it only appears after a live fetch, which crawlers
// never perform). (The snapshot carries no executable inline scripts or inline styles:
// the build-time CSP bans both. The JSON-LD block in index.html is inert data rather than
// an executable script, so script-src does not reach it.)
// Machine-readable metadata (canonical address, social tags, structured data, crawler rules,
// sitemap, llms.txt, llms-full.txt, Markdown twins) carries the deployment's own origin from
// SOTTO_PUBLIC_URL at build time. Illustrative copy keeps the hosted addresses verbatim,
// exactly as <Landing> renders them - the transcript and quickstart are prose, not identity
// claims.
export function publicOrigin(): string {
  const raw = (process.env.SOTTO_PUBLIC_URL ?? "https://getsotto.co.uk").trim();
  // The same value is interpolated into HTML, XML, robots.txt and Markdown.
  // Reject paths, credentials and URL suffixes instead of silently dropping them.
  if (!/^https?:\/\/[^/?#@\\\s]+\/*$/i.test(raw)) {
    throw new Error("sotto-seo: SOTTO_PUBLIC_URL must be a bare HTTP(S) origin");
  }
  const url = new URL(raw);
  if (!/^[a-z0-9.\-]+$|^\[[0-9a-f:]+\]$/i.test(url.hostname)) {
    throw new Error("sotto-seo: Invalid public hostname");
  }
  return url.origin;
}

// The disallowed paths mirror the Caddyfile @ratelimited/@api matchers and the client-side
// routes (/app, /cloud, /s/, /auth/callback). Keep all four in sync with the routers in
// crates/server/src/lib.rs - a new route needs a line here the same day.
const DISALLOWED_PATHS = [
  "/app",
  "/cloud",
  "/s/",
  "/auth",
  "/integrations",
  // /account is the authenticated API; the browser Cloud surface lives at /cloud.
  "/account",
  "/projects",
  "/environments",
  "/orgs",
  "/machine",
  "/billing",
  "/shares",
  "/community",
  "/telemetry",
  "/health",
  "/ops",
  "/server/info",
  "/webhooks",
];

// Search, user retrieval and training agents currently share the same public
// access policy. Every group needs its own private-path exclusions.
const AI_AGENTS = [
  "OAI-SearchBot",
  "ChatGPT-User",
  "GPTBot",
  "ClaudeBot",
  "Claude-SearchBot",
  "Claude-User",
  "PerplexityBot",
  "Perplexity-User",
  "Google-Extended",
  "Applebot-Extended",
];

function disallowRules(): string {
  return DISALLOWED_PATHS.map((path) => `Disallow: ${path}`).join("\n");
}

export function robotsTxt(origin: string): string {
  const rules = disallowRules();
  const aiBlocks = AI_AGENTS.map(
    (agent) => `User-agent: ${agent}\nAllow: /\n${rules}`,
  ).join("\n\n");
  return `# Generated at build time by web/vite.config.ts - edit the template, not the built copy.
# The paths below mirror the Caddyfile matchers; keep them in sync with crates/server/src.
User-agent: *
Allow: /
${rules}

${aiBlocks}

Sitemap: ${origin}/sitemap.xml
`;
}

export function sitemapXml(origin: string): string {
  const entries = [
    { slug: "", updated: landingUpdated },
    ...guidePages,
    ...Array.from(help.pages.keys(), (slug) => ({ slug, updated: undefined })),
  ];
  const seen = new Set<string>();
  const urls = entries.map(({ slug, updated }, index) => {
    if (seen.has(slug) || (index > 0 && (!/^[a-z0-9-]+$/.test(slug) || slug === "index"))) {
      throw new Error(`Duplicate or invalid sitemap slug: ${slug}`);
    }
    seen.add(slug);
    const loc = `${origin}/${slug}`;
    if (updated && (!/^\d{4}-\d{2}-\d{2}$/.test(updated)
      || !Number.isFinite(Date.parse(updated)) || new Date(updated).toISOString().slice(0, 10) !== updated)) {
      throw new Error(`Invalid modification date for ${loc}`);
    }
    const date = updated ? `\n    <lastmod>${updated}</lastmod>` : "";
    return `  <url>\n    <loc>${escHead(loc)}</loc>${date}\n  </url>`;
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
${urls.join("\n")}
</urlset>
`;
}

function securityTxt(origin: string): string {
  const nextYear = new Date();
  nextYear.setUTCFullYear(nextYear.getUTCFullYear() + 1);
  return `Contact: https://github.com/getsotto/sotto/security/advisories/new
Expires: ${nextYear.toISOString().replace(/\.\d{3}Z$/, "Z")}
Preferred-Languages: en
Canonical: ${origin}/.well-known/security.txt
Policy: https://github.com/getsotto/sotto/blob/main/SECURITY.md
`;
}

// Guide pages (/<slug>): one prerendered HTML file each, derived from the
// finished index.html so every route ships the same CSP, SRI hashes, and
// origin handling. Each file swaps the snapshot, head tags (title,
// description, social, canonical, og:type, markdown alternate), and structured
// data graph. Replacements use function replacers throughout, so `$` sequences
// in future copy can never be misread as replacement patterns.
function escHead(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function swapOnce(
  html: string,
  pattern: string | RegExp,
  replacement: string,
  what: string,
): string {
  const found = typeof pattern === "string" ? html.includes(pattern) : pattern.test(html);
  if (!found) {
    throw new Error(`sotto-seo-prerender: ${what} not found while building guide pages`);
  }
  return html.replace(pattern, () => replacement);
}

const JSON_LD_PATTERN = /<script type="application\/ld\+json">[\s\S]*?<\/script>/;

function guideFile(
  base: string,
  origin: string,
  landingMount: string,
  page: SeoPageData,
): string {
  const url = `${origin}/${page.slug}`;
  const description = escHead(page.description);
  const tabTitle = escHead(page.tabTitle);
  let html = swapOnce(
    base,
    landingMount,
    `<div id="root">${snapshotFor(page)}</div>`,
    "landing mount point",
  );
  html = swapOnce(html, /<title>[^<]*<\/title>/, `<title>${tabTitle}</title>`, "title tag");
  // The description tags span several source lines; the patterns tolerate
  // any whitespace there and emit compact single-line replacements.
  html = swapOnce(
    html,
    /<meta\s+name="description"\s+content="[^"]*"\s*\/>/,
    `<meta name="description" content="${description}" />`,
    "meta description",
  );
  html = swapOnce(
    html,
    /<meta property="og:title" content="[^"]*" \/>/,
    `<meta property="og:title" content="${tabTitle}" />`,
    "og:title tag",
  );
  html = swapOnce(
    html,
    /<meta\s+property="og:description"\s+content="[^"]*"\s*\/>/,
    `<meta property="og:description" content="${description}" />`,
    "og:description tag",
  );
  html = swapOnce(
    html,
    '<meta property="og:type" content="website" />',
    '<meta property="og:type" content="article" />',
    "og:type tag",
  );
  html = swapOnce(
    html,
    `<meta property="og:url" content="${origin}/" />`,
    `<meta property="og:url" content="${url}" />`,
    "og:url tag",
  );
  html = swapOnce(
    html,
    `<link rel="canonical" href="${origin}/" />`,
    `<link rel="canonical" href="${url}" />`,
    "canonical link",
  );
  html = swapOnce(
    html,
    /<link\s+rel="alternate"\s+type="text\/markdown"\s+title="Markdown version"\s+href="[^"]*"\s*\/>/,
    `<link rel="alternate" type="text/markdown" title="Markdown version" href="${url}.md" />`,
    "markdown alternate link",
  );
  html = swapOnce(
    html,
    /<meta name="twitter:title" content="[^"]*" \/>/,
    `<meta name="twitter:title" content="${tabTitle}" />`,
    "twitter:title tag",
  );
  html = swapOnce(
    html,
    /<meta\s+name="twitter:description"\s+content="[^"]*"\s*\/>/,
    `<meta name="twitter:description" content="${description}" />`,
    "twitter:description tag",
  );
  return swapOnce(html, JSON_LD_PATTERN, guideJsonLd(page, origin), "JSON-LD script");
}

function landingSpecsSnapshot(): string {
  return `<section id="facts"><h2>At a glance</h2>${factsHtml(landingSpecs)}</section>`;
}

function landingFaqSnapshot(): string {
  const items = landingFaqs
    .map(
      (faq, index) =>
        `<details${index === 0 ? " open" : ""}><summary>${escHead(faq.q)}</summary><p>${inlineHtml(faq.a)}</p></details>`,
    )
    .join("");
  return `<section id="faq"><h2>Frequently asked questions</h2>${items}</section>`;
}

export const pricingSnapshot = (cloudPricingVisible: boolean) => cloudPricingVisible
  ? `<section id="pricing"><h2>Pricing</h2><div class="plans"><div class="plan"><h3>Local and self-hosted</h3><p class="price">Free</p><ul><li>Open-source Sotto, running on your devices or your own server</li><li>Keep control of hosting and operating costs</li><li>Share links remain free for recipients</li></ul></div><div class="plan"><h3>Sotto Cloud</h3><p class="price">£2.99<span class="per"> / person / month</span></p><ul><li>Or £29.99 per person / year</li><li>First 100 named paid seats: £1.99 monthly for 12 months, then £2.99; or £19.99 for the first year, then £29.99</li><li>No trial; hosted access starts after payment is confirmed</li></ul></div></div><p class="muted">Cloud is operated by Sotto and has no SLA. The source is open and can be self-hosted. Prices and applicable taxes are confirmed at checkout. Free one-time links have a limit of three active links per account, one view each, with a seven-day expiry.</p><p class="muted">Or run it yourself: the <a href="https://github.com/getsotto/sotto/blob/main/deploy/README.md">server is self-hostable</a> and Apache-2.0.</p></section>`
  : `<section id="pricing"><h2>Pricing</h2><div class="plans"><div class="plan"><h3>Local and self-hosted</h3><p class="price">Free</p><ul><li>Open-source Sotto, running on your devices or your own server</li><li>Keep control of hosting and operating costs</li><li>Share links remain free for recipients</li></ul></div></div><p class="muted">Cloud availability and current billing options are shown after sign-in. <a href="/cloud">Check your Cloud account</a>. New personal hosted access starts after payment is confirmed. Or run it yourself: the <a href="https://github.com/getsotto/sotto/blob/main/deploy/README.md">server is self-hostable</a> and Apache-2.0.</p></section>`;

export const seoSnapshot = (statusUrl: string | undefined, cloudPricingVisible: boolean) => `<main class="landing">
<header><span class="wordmark">Sotto</span><nav aria-label="Site"><a href="#how">How it works</a><a href="#trust">Trust</a><a href="#pricing">Pricing</a><a href="#guides">Guides</a><a href="https://github.com/getsotto/sotto">GitHub</a><a class="login" href="/app">Log in</a></nav></header>
<section class="hero" id="install"><h1>Stop Slacking your <code>.env</code> files.</h1><p class="lead">Sotto is an <a href="/open-source-secret-manager">open-source secret manager</a> for developers. Import a <code>.env</code> file, run your app with a local vault or share an encrypted environment with your team. Secret names and values are encrypted on your device before they sync.</p><div class="install"><code>curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh</code><button class="sm" type="button" disabled aria-live="polite">Copy</button></div><p class="muted">On Windows, run this in PowerShell:</p><div class="install"><code>irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex</code><button class="sm" type="button" disabled aria-live="polite">Copy</button></div><p class="muted">Prebuilt, signed binaries are available for macOS, Linux, and Windows x86_64. The installers verify the archive’s SHA-256 checksum and, when <code>cosign</code> is installed, its Sigstore signature. Read the <a href="https://github.com/getsotto/sotto/blob/main/install.sh">shell installer</a> or the <a href="https://github.com/getsotto/sotto/blob/main/install.ps1">PowerShell installer</a>. For manual installation, download the ZIP for Windows or the .tar.gz for macOS and Linux from <a href="https://github.com/getsotto/sotto/releases">releases</a>.</p></section>
<pre class="term"><code>$ sotto init
  Save your Emergency Kit - these cannot be recovered:
    Secret Key:   SK1-9FKQ-XXXX-XXXX-XXXX
initialised &#96;acme-api&#96; (dev)

$ sotto set DATABASE_URL
Value:
set DATABASE_URL (acme-api/dev)

$ sotto run -- npm start
ready on http://localhost:3000

$ sotto login

$ sotto push
pushed acme-api/dev - revision 1

$ sotto share DATABASE_URL
share link (acme-api/dev) - burns after 1 view(s):
https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8

$ </code></pre>
<section id="how"><h2>How it works</h2><ol class="steps"><li><strong>Encrypt locally.</strong> Your master password and Secret Key protect your local identity. Each environment has its own vault key.</li><li><strong>Sync ciphertext.</strong> The server stores encrypted snapshots and the metadata it needs to manage access, including account identities and environment revisions. Secret names and values stay encrypted.</li><li><strong>Decrypt on your devices.</strong> One Rust crypto core runs everywhere: the <a href="/cli-secret-manager">CLI secret manager</a> natively, the browser through WebAssembly, with golden vectors in CI proving both produce identical bytes.</li></ol><p>To <a href="/share-env-files">share a <code>.env</code> with your team</a>, grant each member access to the environment they need. Each device decrypts its own copy of the environment key. Use Sotto as an encrypted <a href="/dotenv-alternative">dotenv alternative</a> locally, inject <a href="/ci-cd-secret-manager">CI/CD secrets</a> with expiring machine tokens, or send <a href="/one-time-secret-links">one-time secret links</a> with a view limit and expiry.</p></section>
${landingSpecsSnapshot()}
<section id="trust"><h2>Should you trust this?</h2><p>Not blindly. Sotto is pre-1.0 and has <strong>not had a third-party cryptographic audit</strong> yet. You should know that before putting anything important in it. Here is what you can verify yourself, today:</p><ul><li>A published <a href="https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md">threat model</a> with explicit non-goals.</li><li>One shared crypto core: the CLI and the browser client run the same Rust code, held to byte-for-byte golden vectors in CI.</li><li>Sigstore-signed releases with a documented <a href="https://github.com/getsotto/sotto/blob/main/SECURITY.md">verification procedure</a>.</li><li>The server ping is four anonymous fields, opt-out, and pinned by a unit test. CLI labels for Cloud vault requests are off unless you opt in.</li><li>Apache-2.0, and self-hostable from one docker-compose.</li></ul><p>Honest guidance: use it for your team’s development and staging secrets today. Keep the production crown jewels where they are until the audit.</p></section>
${pricingSnapshot(cloudPricingVisible)}
<section id="open-source"><h2>Open source</h2><p>Apache-2.0. One repo, one crypto core. Star it if Sotto saved you from pasting a <code>.env</code> into Slack; pick a good first issue if you want to help.</p><p class="community-actions"><a href="https://github.com/getsotto/sotto">Star on GitHub</a><a href="https://github.com/getsotto/sotto/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22">Good first issues</a><a href="https://github.com/getsotto/sotto/blob/main/CONTRIBUTING.md">Contributing</a></p></section>
<section id="start"><h2>Get started</h2><pre class="quickstart"><code>sotto init                   # create your identity; SAVE the Emergency Kit
sotto set DATABASE_URL       # hidden prompt; encrypted before it touches disk
sotto import .env            # optional: pull in an existing file, still encrypted locally
sotto run -- npm start       # inject secrets into any command
sotto login &amp;&amp; sotto push    # optional: sync ciphertext via getsotto.co.uk
sotto share DATABASE_URL     # choose link limits for one secret</code></pre><p>You can work offline with a local vault. Run <code>sotto login</code> when you want to sync. To send one value, <a href="/share-secrets-securely">choose who needs access</a> and check when it should end.</p></section>
${landingFaqSnapshot()}
<section id="guides"><h2>Developer guides</h2><p>Looking for a specific command or error? <a href="/help">Search the Sotto help centre</a>.</p><nav aria-label="Guides">${guideDirectoryHtml()}</nav></section>
<footer><nav aria-label="Footer"><a href="https://github.com/getsotto/sotto">GitHub</a><a href="#open-source">Contribute</a><a href="https://github.com/getsotto/sotto/releases">Releases</a><a href="https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md">Threat model</a><a href="https://github.com/getsotto/sotto/blob/main/SECURITY.md">Security policy</a><a href="https://github.com/getsotto/sotto/blob/main/deploy/README.md">Run your own</a>${statusLink(statusUrl)}<a href="/app">Log in</a></nav><p class="muted">Sotto takes its name from <em>sotto voce</em>: in a low voice, in confidence. Apache-2.0.</p></footer>
</main>`;

// Tolerates reformatting of the root div (whitespace, extra attributes) but still fails
// the build when the mount point itself goes missing.
const ROOT_PATTERN = /<div\s+id="root"[^>]*>\s*<\/div>/;

function seoPrerenderPlugin(): Plugin {
  // Captured from the resolved config so the snapshot renders the same configuration the client
  // bundle will, whether it arrived through the shell or through a `.env` file.
  let clientEnv: Record<string, string> = {};
  return {
    name: "sotto-seo-prerender",
    apply: "build",
    configResolved(config) {
      clientEnv = config.env as Record<string, string>;
    },
    transformIndexHtml(html) {
      if (!ROOT_PATTERN.test(html)) {
        throw new Error('sotto-seo-prerender: <div id="root"></div> not found in index.html');
      }
      const origin = publicOrigin();
      const cloudPricingVisible = clientEnv.VITE_CLOUD_PRICING_VISIBLE === "true";
      const withSnapshot = html
        .replace(
          ROOT_PATTERN,
          () => `<div id="root">${seoSnapshot(clientEnv.VITE_STATUS_URL, cloudPricingVisible)}</div>`,
        )
        .split("__SOTTO_PUBLIC_URL__")
        .join(origin);
      if (JSON_LD_PATTERN.test(withSnapshot)) {
        return withSnapshot.replace(
          JSON_LD_PATTERN,
          () => landingJsonLd(origin, pkg.version, cloudPricingVisible),
        );
      }
      return withSnapshot;
    },
    generateBundle() {
      const origin = publicOrigin();
      const cloudPricingVisible = clientEnv.VITE_CLOUD_PRICING_VISIBLE === "true";
      for (const { fileName, source } of helpAssets) {
        this.emitFile({ type: "asset", fileName, source });
      }
      this.emitFile({ type: "asset", fileName: "robots.txt", source: robotsTxt(origin) });
      this.emitFile({ type: "asset", fileName: "sitemap.xml", source: sitemapXml(origin) });
      this.emitFile({ type: "asset", fileName: "llms.txt", source: llmsTxt(origin, pkg.version) });
      this.emitFile({
        type: "asset",
        fileName: "llms-full.txt",
        source: llmsFullTxt(origin, pkg.version, cloudPricingVisible),
      });
      this.emitFile({
        type: "asset",
        fileName: "index.md",
        source: landingMarkdown(origin, pkg.version, cloudPricingVisible),
      });
      for (const page of guidePages) {
        this.emitFile({
          type: "asset",
          fileName: `${page.slug}.md`,
          source: guideMarkdown(page, origin),
        });
      }
      this.emitFile({
        type: "asset",
        fileName: ".well-known/security.txt",
        source: securityTxt(origin),
      });
    },
    // Guide files derive from the finished index.html on disk, not from the
    // bundle: HTML transforms run after bundle generation, so this is the
    // first hook that can see the transformed page with its CSP and SRI.
    writeBundle(options) {
      const dir = options.dir ?? "dist";
      const origin = publicOrigin();
      const base = readFileSync(join(dir, "index.html"), "utf8");
      const landingMount = `<div id="root">${seoSnapshot(clientEnv.VITE_STATUS_URL, clientEnv.VITE_CLOUD_PRICING_VISIBLE === "true")}</div>`;
      for (const page of guidePages) {
        writeFileSync(
          join(dir, `${page.slug}.html`),
          guideFile(base, origin, landingMount, page),
        );
      }
      for (const [slug, page] of help.pages) {
        writeFileSync(join(dir, `${slug}.html`), helpHtml(page, help.sections, origin, helpPolicy));
        writeFileSync(join(dir, `${slug}.md`), helpMarkdown(page, help.sections, origin));
      }
    },
  };
}

// Dev only: proxy the API endpoints so the browser talks to a single origin (keeps CSP
// `connect-src 'self'` and the session cookie same-origin). Production serves the web app and API
// from one origin (a reverse proxy). `/auth/callback` is intentionally NOT proxied - it's the SPA's
// post-login page, whereas `/auth/github/*` are the server's OAuth endpoints.
// `SOTTO_API_URL` overrides the target (the funnel regression suite runs its own server instance
// on a non-default port so it can't collide with one a developer already has running locally).
const api = {
  target: process.env.SOTTO_API_URL ?? "http://localhost:8080",
  changeOrigin: true,
};

const apiProxy = {
  "/server/info": api,
  "/auth/github": api,
  "/auth/me": api,
  "/auth/logout": api,
  "/account": api,
  "/billing": api,
  "/projects": api,
  "/environments": api,
  "/orgs": api,
  "/shares": api,
  "/community": api,
};

// Preview must expose the same HTTP status and canonical paths as Caddy.
// Vite's development server still needs the SPA fallback for hot reloading.
function previewRoutesPlugin(): Plugin {
  const slugs = new Set([...guidePages.map((page) => page.slug), ...help.pages.keys()]);
  function route(req: IncomingMessage, res: ServerResponse, next: () => void, development = false): void {
    // A request target can start with two slashes. Treat it as a path here,
    // never a protocol-relative URL with a host supplied by the caller.
    const target = req.url ?? "/";
    const query = target.indexOf("?");
    const rawPath = query < 0 ? target : target.slice(0, query);
    const search = target.slice(rawPath.length);
    let pathname: string;
    try {
      pathname = decodeURIComponent(rawPath);
    } catch {
      if (development) return next();
      res.statusCode = 400;
      res.end();
      return;
    }
    // Only handle the static help namespace in dev. Other routes still use
    // Vite's normal development middleware and application fallback.
    if (development && !/^\/+help(?:[-./]|$)/.test(pathname)) return next();
    const alias = /^\/([a-z0-9-]+)(?:\/|\.html)?$/.exec(pathname);
    // The preview file server strips a trailing slash even from file names.
    if (pathname.startsWith("//") || /^\/[a-z0-9-]+\.(?:html|md)\/$/.test(pathname)) {
      res.statusCode = 404;
      res.end();
      return;
    }
    const home = ["/index", "/index.html", "/index/"].includes(pathname);
    const canonical = home ? "/" : alias && slugs.has(alias[1]) ? `/${alias[1]}` : null;
    if (canonical && canonical !== rawPath) {
      res.statusCode = 301;
      res.setHeader("Location", canonical + search);
      res.end();
      return;
    }
    if (development) {
      const file = /^\/([a-z0-9-]+)(\.md)?$/.exec(pathname);
      const page = file && help.pages.get(file[1]);
      if (!file || !page) {
        res.statusCode = 404;
        res.end();
        return;
      }
      res.setHeader("Content-Type", file[2] ? "text/markdown; charset=utf-8" : "text/html; charset=utf-8");
      res.end(file[2] ? helpMarkdown(page, help.sections, publicOrigin())
        : helpHtml(page, help.sections, publicOrigin(), helpPolicy));
      return;
    }
    if (/^\/(?:(?:app|cloud)\/?|auth\/callback|s\/[^/]+\/?)$/.test(pathname)
        || vaultDestination(pathname)) {
      res.setHeader("X-Robots-Tag", "noindex, nofollow");
      req.url = "/index.html" + search;
    }
    next();
  }
  return {
    name: "sotto-preview-routes",
    config(_, { isPreview }) {
      if (isPreview) return { appType: "mpa" };
    },
    // Vite's SPA fallback otherwise serves the homepage for help links in dev.
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        if (req.method !== "GET" && req.method !== "HEAD") return next();
        const path = req.url?.split("?", 1)[0] ?? "";
        const asset = helpAssets.find(({ fileName }) => "/" + fileName === path);
        if (asset) {
          res.setHeader("Content-Type", asset === stylesheet ? "text/css" : "text/javascript");
          res.end(asset.source);
          return;
        }
        route(req, res, next, true);
      });
    },
    configurePreviewServer(server) {
      server.middlewares.use(route);
    },
  };
}

export default defineConfig({
  plugins: [react(), cspPlugin(), sriPlugin(), seoPrerenderPlugin(), previewRoutesPlugin()],
  build: { target: "es2022" },
  server: { proxy: apiProxy },
  // Same proxy for `vite preview` (the built production bundle, not dev-server HMR) - the funnel
  // regression suite drives this against a real server, and needs the same single-origin
  // cookie/CSP behaviour production's Caddy topology provides, without standing up Caddy itself.
  preview: { proxy: apiProxy },
});
