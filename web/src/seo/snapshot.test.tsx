import { describe, expect, it } from "vitest";
import { robotsTxt } from "../../vite.config";
import { guideBySlug, guidePages, landingFaqs, landingSpecs, type SeoPageData } from "./pages";
import {
  faqJsonLd,
  guideJsonLd,
  guideMarkdown,
  inlineHtml,
  landingJsonLd,
  landingMarkdown,
  llmsFullTxt,
  llmsTxt,
  SITE_DESCRIPTION,
  SITE_TITLE,
  snapshotFor,
} from "./snapshot";

const syntheticGuide: SeoPageData = {
  slug: "rendering-contracts",
  topic: "Local development",
  navLabel: "Rendering contracts",
  tabTitle: "Rendering contracts",
  description: "Synthetic rendering fixture",
  keywords: ["synthetic", "rendering"],
  h1: 'Guide & <not-a-heading> > "quoted"',
  lead: 'Use `sotto show` when A & B < C > D and keep "quotes".',
  quickFacts: [
    { label: "Fact & <tag>", value: "Supports `code` and [a link](/share-env-files)." },
  ],
  ctaSecondary: {
    label: 'Read "A&B" <now>',
    href: '/guides?mode="safe"&next=<done>',
  },
  stepsTitle: 'Steps & <checks> > "expectations"',
  steps: [
    { head: 'Keep & <head> > "text".', body: 'Run `sotto inspect` & verify <output>.' },
    { head: "Keep attributes intact.", body: "Query strings remain data." },
    { head: "Keep terminal text literal.", body: "Backticks there are not markup." },
  ],
  comparison: {
    title: "Comparison & <table-check>",
    columns: ["Dimension", "Sotto"],
    rows: [["Cipher | Mode", "`XChaCha20` & <safe>"]],
  },
  example: {
    title: "A <worked> example",
    language: "sh",
    code: 'printf "<example>&" && echo "$HOME"',
    note: "Inspect [the sample](/share-env-files).",
  },
  terminal: [
    { text: 'printf "<terminal-node>&value" `literal` > output', kind: "cmd" },
    { text: 'result & <literal> > "quoted" `ticks`', kind: "value" },
  ],
  faqs: [
    {
      q: 'Can JSON-LD keep "quotes" & `code`?',
      a: 'Yes, including a literal </script> sequence & `backticks` and [a link](/share-env-files).',
    },
    { q: "Is the script still singular?", a: "Yes." },
    { q: "Does it parse?", a: "Yes." },
  ],
  citations: ["https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md"],
  closingTitle: "Rendering stays predictable",
  closingBody: "Authored content remains text.",
};

function parsedSnapshot(page: SeoPageData): HTMLDivElement {
  const root = document.createElement("div");
  root.innerHTML = snapshotFor(page);
  return root;
}

function guide(slug: string) {
  const page = guideBySlug(slug);
  if (!page) throw new Error(`unknown guide: ${slug}`);
  return page;
}

describe("share guide security copy", () => {
  it("explains how a new teammate publishes a key before receiving a grant", () => {
    const page = guide("share-env-files");
    const html = parsedSnapshot(page).textContent!;
    const md = guideMarkdown(page, "https://example.test");
    for (const text of [html, md]) {
      expect(text).toContain("empty personal project");
      expect(text).toContain("sotto login");
      expect(text.indexOf("sotto push")).toBeGreaterThan(text.indexOf("sotto login"));
      expect(text.indexOf("sotto grant")).toBeGreaterThan(text.indexOf("sotto push"));
      expect(text).toContain("separate directory");
    }
  });

  it("describes bearer access and retained ciphertext", () => {
    const overviewPage = guide("share-secrets-securely");
    const overview = snapshotFor(overviewPage);
    expect(overview).toContain("Anyone with the complete link can use it while it is active.");
    expect(overview).not.toContain("only the person you send it to");
    expect(overviewPage.description).not.toContain("readable only by the recipient");

    const oneTime = snapshotFor(guide("one-time-secret-links"));
    expect(oneTime).toContain("The complete link is a bearer credential");
    expect(oneTime).toContain("The server retains the encrypted blob after the link is used");
    expect(oneTime).not.toContain("useless to anyone but its first reader");

    const passwordPage = guide("send-password-securely");
    const password = snapshotFor(passwordPage);
    expect(password).toContain("without putting the password in chat or email");
    expect(password).not.toContain("no copy left in chat or email");
    expect(passwordPage.description).toContain("without putting the password in chat or email");
  });
});

describe("guide rendering contracts", () => {
  it("preserves special characters and applies backtick markup only to prose", () => {
    const root = parsedSnapshot(syntheticGuide);

    const heading = root.querySelector("h1");
    expect(heading?.textContent).toBe(syntheticGuide.h1);
    expect(root.querySelector("not-a-heading")).toBeNull();

    const lead = root.querySelector("p.lead");
    expect(lead?.textContent).toBe(syntheticGuide.lead.replace(/`/g, ""));
    expect(lead?.querySelector("code")?.textContent).toBe("sotto show");

    const facts = root.querySelector("section.summary dl.facts");
    expect(facts?.querySelector("dt")?.textContent).toBe("Fact & <tag>");
    expect(facts?.querySelector("dd code")?.textContent).toBe("code");
    expect(facts?.querySelector("dd a")?.getAttribute("href")).toBe("/share-env-files");

    const table = root.querySelector("section.comparison table");
    expect(table?.querySelector("thead th")?.textContent).toBe("Dimension");
    expect(table?.querySelector("tbody th")?.textContent).toBe("Cipher | Mode");
    expect(table?.querySelector("tbody td code")?.textContent).toBe("XChaCha20");
    expect(table?.querySelector("safe")).toBeNull();

    const terminal = root.querySelector("pre.term");
    expect(terminal?.textContent).toBe(syntheticGuide.terminal.map((line) => line.text).join("\n"));
    const prompts = terminal?.querySelectorAll('[role="img"][aria-label="Shell command"]');
    expect(prompts).toHaveLength(1);
    expect(prompts?.[0].getAttribute("aria-hidden")).toBeNull();
    const example = root.querySelectorAll("pre.term code")[1];
    expect(example.textContent).toBe(syntheticGuide.example?.code);
    expect(example.querySelector("example")).toBeNull();
    const markdown = guideMarkdown(syntheticGuide, "https://example.test");
    expect(markdown).toContain("```console\n$ " + syntheticGuide.terminal[0].text + "\n" + syntheticGuide.terminal[1].text + "\n```");
    expect(markdown).toContain("```sh\n" + syntheticGuide.example?.code + "\n```");
    expect(markdown).toContain("Inspect [the sample](https://example.test/share-env-files).");
    expect(terminal?.querySelector("terminal-node")).toBeNull();
    expect(terminal?.querySelector("code code")).toBeNull();
  });

  it("renders safe markdown links and keeps unsafe schemes as plain text", () => {
    const root = document.createElement("div");
    root.innerHTML = inlineHtml(
      "Read [the `.env` guide](/share-env-files), [docs](https://getsotto.co.uk/docs), and [bad](javascript:alert(1)).",
    );
    const anchors = Array.from(root.querySelectorAll("a"));
    expect(anchors).toHaveLength(2);
    expect(anchors[0].getAttribute("href")).toBe("/share-env-files");
    expect(anchors[0].querySelector("code")?.textContent).toBe(".env");
    expect(anchors[1].getAttribute("href")).toBe("https://getsotto.co.uk/docs");
    expect(root.textContent).toContain("[bad](javascript:alert(1))");
  });

  it("includes semantic breadcrumb navigation on guide pages", () => {
    const root = parsedSnapshot(guide("open-source-secret-manager"));
    const breadcrumb = root.querySelector('nav[aria-label="Breadcrumb"]');
    expect(breadcrumb).not.toBeNull();
    expect(breadcrumb?.querySelector("a")?.getAttribute("href")).toBe("/");
    expect(breadcrumb?.querySelector('[aria-current="page"]')?.textContent).toBe(
      "Open-source secret manager",
    );
  });

  it("preserves quoted secondary-link text and its query-string href", () => {
    const root = parsedSnapshot(syntheticGuide);
    const link = root.querySelector<HTMLAnchorElement>("a.btn.ghost");

    expect(link?.textContent).toBe(syntheticGuide.ctaSecondary.label);
    expect(link?.getAttribute("href")).toBe(syntheticGuide.ctaSecondary.href);
    expect(Array.from(link?.attributes ?? [], (attribute) => attribute.name).sort()).toEqual([
      "class",
      "href",
    ]);
    expect(link?.querySelector("now")).toBeNull();
  });

  it("keeps FAQ JSON-LD as one parseable script when an answer contains </script>", () => {
    const root = document.createElement("div");
    root.innerHTML = faqJsonLd(syntheticGuide);
    const scripts = root.querySelectorAll('script[type="application/ld+json"]');

    expect(scripts).toHaveLength(1);
    const data = JSON.parse(scripts[0].textContent ?? "") as {
      mainEntity: Array<{ name: string; acceptedAnswer: { text: string } }>;
    };
    expect(data.mainEntity[0]).toEqual({
      "@type": "Question",
      name: syntheticGuide.faqs[0].q.replace(/`/g, ""),
      acceptedAnswer: {
        "@type": "Answer",
        text: "Yes, including a literal </script> sequence & backticks and a link.",
      },
    });
  });

  it("emits TechArticle with speakable/dateModified/citation, BreadcrumbList, HowTo, and FAQPage", () => {
    const root = document.createElement("div");
    root.innerHTML = guideJsonLd(syntheticGuide, "https://getsotto.co.uk", "2026-12-01");
    const scripts = root.querySelectorAll('script[type="application/ld+json"]');
    expect(scripts).toHaveLength(1);

    const parsed = JSON.parse(scripts[0].textContent ?? "") as {
      "@graph": Array<Record<string, unknown>>;
    };
    const types = parsed["@graph"].map((node) => node["@type"]);
    expect(types).toEqual([
      "WebSite",
      "Organization",
      "TechArticle",
      "BreadcrumbList",
      "HowTo",
      "FAQPage",
    ]);

    const article = parsed["@graph"].find((n) => n["@type"] === "TechArticle");
    expect(article?.dateModified).toBe("2026-12-01");
    expect(article?.citation).toEqual(syntheticGuide.citations);
    expect(article?.speakable).toMatchObject({ "@type": "SpeakableSpecification" });
  });

  it("lists a guide's citations as a Primary sources section with readable link names", () => {
    const page = guide("share-secrets-securely");
    const root = parsedSnapshot(page);
    const headings = [...root.querySelectorAll("h2")].map((h) => h.textContent);
    expect(headings).toContain("Primary sources");
    const links = [...root.querySelectorAll("a")].filter((a) =>
      (page.citations ?? []).includes(a.getAttribute("href") ?? ""),
    );
    expect(links.map((a) => a.getAttribute("href"))).toEqual(page.citations);
    expect(links.map((a) => a.textContent)).toEqual(["THREAT-MODEL.md", "SECURITY.md"]);
  });

  it("renders no Primary sources section when a guide has no citations", () => {
    const { citations: _citations, ...uncited } = syntheticGuide;
    for (const page of [uncited, { ...syntheticGuide, citations: [] }]) {
      const root = parsedSnapshot(page);
      const headings = [...root.querySelectorAll("h2")].map((h) => h.textContent);
      expect(headings).not.toContain("Primary sources");
    }
  });
});

describe("landing structured data, GEO markdown outputs, and robots.txt", () => {
  it("exposes SoftwareSourceCode, knowsAbout, SpeakableSpecification, and pricing parity", () => {
    const hiddenRoot = document.createElement("div");
    hiddenRoot.innerHTML = landingJsonLd("https://getsotto.co.uk", "0.12.0", false, "2026-12-01");
    const hiddenData = JSON.parse(
      hiddenRoot.querySelector('script[type="application/ld+json"]')?.textContent ?? "",
    ) as { "@graph": Array<Record<string, unknown>> };

    const website = hiddenData["@graph"].find((n) => n["@type"] === "WebSite");
    expect(website?.name).toBe("Sotto");
    expect(website?.alternateName).toContain("getsotto");

    const org = hiddenData["@graph"].find((n) => n["@type"] === "Organization");
    expect(org?.knowsAbout).toContain("Zero-Knowledge Cryptography");
    expect(org?.knowsAbout).toContain("Model Context Protocol (MCP)");
    expect(org?.contactPoint).toMatchObject({ email: "security@getsotto.dev" });

    const software = hiddenData["@graph"].find(
      (n) => Array.isArray(n["@type"]) && (n["@type"] as string[]).includes("SoftwareApplication"),
    );
    expect(software?.["@type"]).toEqual(["SoftwareApplication", "SoftwareSourceCode"]);
    expect(software?.codeRepository).toBe("https://github.com/getsotto/sotto");
    expect(software?.programmingLanguage).toEqual(["Rust", "TypeScript", "WebAssembly"]);
    expect(software?.softwareHelp).toBe("https://getsotto.co.uk/#guides");
    expect(software).not.toHaveProperty("screenshot");
    expect(software?.applicationSubCategory).toBe("Secret Manager");
    expect(software?.operatingSystem).toEqual(["macOS", "Linux", "Windows", "Web"]);
    expect(software?.softwareVersion).toBe("0.12.0");
    expect(software?.offers).toMatchObject({ "@type": "Offer", price: "0", priceCurrency: "GBP" });

    const webPage = hiddenData["@graph"].find((n) => n["@type"] === "WebPage");
    expect(webPage?.dateModified).toBe("2026-12-01");
    expect(webPage?.speakable).toMatchObject({ "@type": "SpeakableSpecification" });

    const visibleRoot = document.createElement("div");
    visibleRoot.innerHTML = landingJsonLd("https://getsotto.co.uk", "0.12.0", true, "2026-12-01");
    const visibleData = JSON.parse(
      visibleRoot.querySelector('script[type="application/ld+json"]')?.textContent ?? "",
    ) as { "@graph": Array<Record<string, unknown>> };
    const visibleSoftware = visibleData["@graph"].find(
      (n) => Array.isArray(n["@type"]) && (n["@type"] as string[]).includes("SoftwareApplication"),
    );
    const offers = visibleSoftware?.offers as Array<{ price: string }>;
    expect(offers.map((o) => o.price)).toEqual(["0", "2.99", "29.99"]);
  });

  it("emits llms.txt, llms-full.txt, and standalone Markdown twins with absolute links", () => {
    const origin = "https://getsotto.co.uk";
    const index = llmsTxt(origin, "0.12.0");
    expect(index).toContain("# Sotto (getsotto)");
    expect(index).toContain("Current version: 0.12.0");
    expect(index).toContain(`${origin}/llms-full.txt`);
    expect(index).toContain(`${origin}/index.md`);
    expect(index).toContain("has not yet undergone a third-party cryptographic audit");
    expect(index).toContain("sotto mcp");

    const fullHidden = llmsFullTxt(origin, "0.12.0", false);
    expect(fullHidden).toContain("## Cryptographic architecture and key hierarchy");
    expect(fullHidden).toContain("## Threat model and explicit non-goals");
    expect(fullHidden).toContain("## Architectural comparison");
    expect(fullHidden).not.toContain("£2.99");
    expect(fullHidden).not.toMatch(/\]\(\/[a-z]/);

    const fullVisible = llmsFullTxt(origin, "0.12.0", true);
    expect(fullVisible).toContain("£2.99 / person / month");

    const landingMd = landingMarkdown(origin, "0.12.0", false);
    expect(landingMd).toContain("## At a glance");
    expect(landingMd).not.toMatch(/\]\(\/[a-z]/);

    for (const page of guidePages) {
      expect(index).toContain(`${origin}/${page.slug}`);
      expect(index).toContain(`${origin}/${page.slug}.md`);
      expect(fullHidden).toContain(`Canonical URL: ${origin}/${page.slug}`);

      const md = guideMarkdown(page, origin);
      expect(md).toContain(`# ${page.h1}`);
      expect(md).toContain(`Canonical URL: ${origin}/${page.slug}`);
      expect(md).not.toMatch(/\]\(\/[a-z]/);
      expect(md).not.toContain("—");
      expect(md).not.toContain("–");
    }

    const syntheticMd = guideMarkdown(syntheticGuide, origin);
    expect(syntheticMd).toContain("Cipher \\| Mode");
    expect(syntheticMd).toContain(`(${origin}/share-env-files)`);
  });

  it("explicitly allows major AI search bots while keeping private and integration routes disallowed", () => {
    const robots = robotsTxt("https://getsotto.co.uk");
    for (const bot of [
      "OAI-SearchBot",
      "ChatGPT-User",
      "GPTBot",
      "ClaudeBot",
      "Claude-SearchBot",
      "PerplexityBot",
      "Google-Extended",
    ]) {
      expect(robots).toContain(`User-agent: ${bot}\nAllow: /\n`);
    }
    expect(robots).toContain("Disallow: /integrations");
    expect(robots).toContain("Disallow: /app");
    expect(robots).toContain("Disallow: /s/");
    expect(robots).toContain("Sitemap: https://getsotto.co.uk/sitemap.xml");
  });
});

describe("SEO and GEO content hygiene across all routes", () => {
  it("enforces title length, description length, uniqueness, and house punctuation rules", () => {
    expect(SITE_TITLE.length).toBeLessThanOrEqual(65);
    expect(SITE_DESCRIPTION.length).toBeGreaterThanOrEqual(110);
    expect(SITE_DESCRIPTION.length).toBeLessThanOrEqual(165);
    expect(SITE_TITLE).toContain("Sotto");
    expect(SITE_TITLE.toLowerCase()).toContain("secret manager");
    expect(SITE_DESCRIPTION.toLowerCase()).toContain("getsotto");

    const slugs = new Set<string>();
    const titles = new Set<string>();
    const descriptions = new Set<string>();

    for (const page of guidePages) {
      expect(slugs.has(page.slug)).toBe(false);
      slugs.add(page.slug);

      expect(titles.has(page.tabTitle)).toBe(false);
      titles.add(page.tabTitle);
      expect(page.tabTitle.length).toBeLessThanOrEqual(65);
      expect(page.tabTitle).toContain("Sotto");

      expect(descriptions.has(page.description)).toBe(false);
      descriptions.add(page.description);
      expect(page.description.length).toBeGreaterThanOrEqual(110);
      expect(page.description.length).toBeLessThanOrEqual(165);

      const rendered = snapshotFor(page);
      expect(rendered).not.toMatch(/\[[^\]]+\]\(https?:\/\//);
      expect(rendered).not.toMatch(/\[[^\]]+\]\(\//);
      expect(rendered).not.toContain("—");
      expect(rendered).not.toContain("–");
    }

    for (const spec of landingSpecs) {
      expect(spec.label).not.toContain("—");
      expect(spec.value).not.toContain("—");
      expect(spec.label).not.toContain("–");
      expect(spec.value).not.toContain("–");
    }

    for (const faq of landingFaqs) {
      expect(faq.q).not.toContain("—");
      expect(faq.a).not.toContain("—");
      expect(faq.q).not.toContain("–");
      expect(faq.a).not.toContain("–");
    }
  });
});

describe("question permalinks", () => {
  it("gives every question a unique id and a link that points at it", () => {
    for (const page of guidePages) {
      const root = parsedSnapshot(page);
      const details = Array.from(root.querySelectorAll("details"));
      expect(details).toHaveLength(page.faqs.length);
      const ids = details.map((item) => item.id);
      expect(ids).not.toContain("");
      expect(new Set(ids).size).toBe(ids.length);
      for (const item of details) {
        expect(item.querySelector(`a[href="#${item.id}"]`)).not.toBeNull();
      }
    }
  });
});
