import { createHash } from "node:crypto";
import { IncomingMessage, ServerResponse } from "node:http";
import { Socket } from "node:net";

import type { Connect, Plugin, ViteDevServer } from "vite";
import { describe, expect, it, vi } from "vitest";
import { searchScript, stylesheet } from "../../reference/assets";
import { heading, helpSlug, loadHelp, readSection, sourceBase } from "../../reference/catalogue";
import { guides } from "../../reference/labels";
import { helpHtml, helpMarkdown } from "../../reference/render";
import config from "../../vite.config";
import { helpLanguages } from "./help";
import { guidePages } from "./pages";
import { escapeHtml, llmsFullTxt, llmsTxt, plainText } from "./snapshot";

const origin = "https://docs.example.test";
const { pages, sections } = loadHelp();

describe("the multilingual help centre", () => {
  it("keeps revocation out of the copyable example until CI has switched tokens", () => {
    const topic = pages.get("help-teams-manage-and-replace-machine-tokens")!.topic!;
    expect(topic.example).toBe("sotto token ls --json");
    for (const { tag } of helpLanguages) {
      const [, , prepare, verify] = topic.copy[tag];
      expect(prepare, tag).toMatch(/sotto token ls --json.*token_id.*sotto token create/);
      expect(prepare, tag).not.toContain("sotto token revoke");
      expect(verify, tag).toContain("sotto token revoke <old-token-id>");
    }
  });

  it("distinguishes the personal payer option from the organisation selector in each edition", () => {
    const topic = pages.get("help-cloud-choose-an-authorised-transfer-admin")!.topic!;
    for (const { tag } of helpLanguages) {
      const [, answer, action] = topic.copy[tag];
      expect(answer, tag).toContain("Member pays personally");
      expect(action, tag).toContain("Other payer administrator");
    }
  });

  it("keeps dev aliases and missing help files out of the app shell", () => {
    const plugin = config.plugins?.find((entry) => entry && typeof entry === "object"
      && "name" in entry && entry.name === "sotto-preview-routes") as Plugin;
    const configure = plugin.configureServer;
    if (typeof configure !== "function") throw new Error("Missing dev route handler");
    const use = vi.fn();
    configure({ middlewares: { use } } as unknown as ViteDevServer);
    const handle = use.mock.calls[0][0] as Connect.NextHandleFunction;
    const request = (url: string) => {
      const req = new IncomingMessage(new Socket());
      req.method = "GET";
      req.url = url;
      const res = new ServerResponse(req);
      const next = vi.fn();
      handle(req, res, next);
      return { status: res.statusCode, location: res.getHeader("location"), next, type: res.getHeader("content-type") };
    };
    for (const path of ["/help-fr/", "/help-fr.html", "/%68elp-fr"]) {
      const result = request(path + "?ref=one&ref=two");
      expect(result.status).toBe(301);
      expect(result.location).toBe("/help-fr?ref=one&ref=two");
      expect(result.next).not.toHaveBeenCalled();
    }
    for (const path of ["/help-fr.md/", "/help-missing.html", "/help-fr.html/"]) {
      expect(request(path).status).toBe(404);
    }
    expect(request("/help-fr").type).toContain("text/html");
    expect(request("/help-fr.md").type).toContain("text/markdown");
    expect(request("/helpful").next).toHaveBeenCalledOnce();
    expect(request("/app").next).toHaveBeenCalledOnce();
  });

  it("lists each complete edition, including all sections, in discovery files", () => {
    const index = llmsTxt(origin);
    const full = llmsFullTxt(origin, "0.16.0", false);
    const total = sections.reduce((sum, group) => sum + group.topics.length, 0);
    expect(total).toBeGreaterThanOrEqual(190);
    expect(pages.size).toBe(helpLanguages.length * (1 + sections.length + total));
    for (const language of helpLanguages) {
      const url = origin + "/" + language.slug;
      expect(index).toContain(`(${url}.md)`);
      expect(full).toContain(`(${url}.md)`);
      const home = pages.get(language.slug)!;
      const html = helpHtml(home, sections, origin, "");
      const md = helpMarkdown(home, sections, origin);
      for (const section of sections) {
        const slug = helpSlug({ language, section });
        const page = pages.get(slug)!;
        expect(html).toContain(`href="/${slug}"`);
        expect(md).toContain(`(${origin}/${slug}.md)`);
        expect(guidePages.some(({ slug }) => slug === guides[section.area])).toBe(true);
        const directory = helpHtml(page, sections, origin, "");
        const overview = helpMarkdown(page, sections, origin);
        for (const topic of section.topics) {
          const address = helpSlug({ language, section, topic });
          expect(pages.has(address)).toBe(true);
          expect(directory).toContain(`href="/${address}"`);
          expect(html).toContain(`href="/${address}"`);
          expect(md).toContain(`(${origin}/${address}.md)`);
          expect(overview.includes(topic.copy[language.tag][1]), address).toBe(true);
        }
      }
    }
  });

  it("pairs every canonical URL with reciprocal language links and the same answer in Markdown", () => {
    const titles = new Set<string>();
    for (const [slug, page] of pages) {
      const { language, topic } = page;
      const url = origin + "/" + slug;
      const html = helpHtml(page, sections, origin, "default-src 'none'");
      const md = helpMarkdown(page, sections, origin);
      const [title, description] = heading(page);
      const titleKey = language.tag + "/" + plainText(title).toLowerCase();
      expect(titles.has(titleKey), slug).toBe(false);
      titles.add(titleKey);
      expect(html, slug).toContain(`<html lang="${language.tag}">`);
      expect(html, slug).toContain(`<link rel="canonical" href="${url}">`);
      expect(html, slug).toContain(`type="text/markdown" href="${url}.md"`);
      expect(html, slug).toContain(`<meta name="description" content="${escapeHtml(plainText(description))}">`);
      expect(md, slug).toContain(`Canonical URL: ${url}\n`);
      expect(html.match(/<h1>/g)).toHaveLength(1);
      const raw = html.match(/<script type="application\/ld\+json">(.*?)<\/script>/s)![1];
      const [node, trail] = JSON.parse(raw)["@graph"];
      expect([node.url, node.inLanguage, node.name]).toEqual([url, language.tag, plainText(title)]);
      expect(trail.itemListElement.at(-1).item).toBe(url);
      expect(node["@type"]).toBe(topic ? "TechArticle" : "CollectionPage");
      for (const edition of helpLanguages) {
        const target = helpSlug({ ...page, language: edition });
        expect(pages.has(target), target).toBe(true);
        expect(html, slug).toContain(`hreflang="${edition.tag}" href="${origin}/${target}"`);
        if (edition.tag === "en") expect(html).toContain(`hreflang="x-default" href="${origin}/${target}"`);
      }
      if (topic) {
        expect(html).toContain(`<pre><code>${escapeHtml(topic.example)}</code></pre>`);
        expect(md).toContain("\n" + topic.example + "\n");
        for (const line of topic.copy[language.tag]) expect(md).toContain(line);
        expect(node.citation).toBe(sourceBase + topic.source);
        expect(md).toContain(node.citation);
        expect(html).not.toContain(searchScript.fileName);
      }
    }
  }, 15000);

  it("pins the stylesheet and search code, and escapes text, example and JSON data separately", () => {
    const home = helpHtml(pages.get("help")!, sections, origin, "");
    for (const { source, fileName } of [stylesheet, searchScript]) {
      const digest = createHash("sha384").update(source).digest("base64");
      expect(home).toContain(`/${fileName}" integrity="sha384-${digest}" crossorigin="anonymous"`);
    }
    const section = sections[0];
    const original = section.topics[0];
    const text = '</script><em>" & $1</em>';
    const topic = { ...original, example: text, copy: { ...original.copy } };
    topic.copy.en = [text, text, text, text];
    const html = helpHtml({ language: helpLanguages[0], section: { ...section, topics: [topic] }, topic }, sections, origin, "");
    expect(html).not.toContain("</script><em>");
    expect(html).toContain(`<h1>${escapeHtml(text)}</h1>`);
    expect(html).toContain(`<code>${escapeHtml(text)}</code>`);
    expect(html).toContain("\\u003c/script>");
    const markdown = helpMarkdown({ language: helpLanguages[0], section, topic }, sections, origin);
    expect(markdown.split("```")[0]).not.toContain("<em>");
    expect(markdown.split("```")[1]).toContain(text);
    expect(markdown.split("```")[2]).toContain("&lt;em&gt;");
  });

  it("rejects incomplete translations, unsafe references and invalid paths", () => {
    const row = {
      slug: "example", source: "README.md#L5-L7", example: "sotto help",
      en: ["Title", "Answer", "Action", "Check"],
    };
    const translation = ["Titel", "Antwort", "Schritt", "Kontrolle"];
    const read = (entry: unknown, locale: unknown) =>
      readSection("vault", (name) => name === "vault.json" ? [entry] : locale);
    expect(() => read(row, {})).toThrow("translation keys");
    expect(() => read(row, { stale: translation })).toThrow("Incomplete help copy");
    expect(() => read(row, { example: translation.slice(1) })).toThrow("Incomplete help copy");
    expect(() => read(row, { example: row.en })).toThrow("Untranslated");
    expect(() => read(row, { example: ["Titel", "`--hilfe`", "Schritt", "Kontrolle"] })).toThrow("code literal");
    expect(() => read({ ...row, slug: "a/b" }, { example: translation })).toThrow("slug");
    for (const source of ["../other#L1-L3", "file#L2-L1", "https://example.test", "file#L0-L2"]) {
      expect(() => read({ ...row, source }, { example: translation })).toThrow("Invalid source");
    }
  });
});
