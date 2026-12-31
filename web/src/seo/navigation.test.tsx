import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { IndexHtmlTransformContext, Plugin } from "vite";

import config from "../../vite.config";
import { Landing } from "../Landing";
import { guidePages } from "./pages";
import { guideMarkdown, landingJsonLd, snapshotFor } from "./snapshot";

const originalPages = [...guidePages];
const originalLinks = [
  ["/share-secrets-securely", "Share secrets"],
  ["/share-env-files", "Share .env files"],
  ["/one-time-secret-links", "One-time links"],
  ["/share-api-keys-securely", "Share API keys"],
  ["/send-password-securely", "Send passwords"],
  ["/self-hosted-secret-management", "Self-hosting"],
  ["/open-source-secret-manager", "Open-source secret manager"],
  ["/compare-secret-managers", "Compare"],
  ["/cli-secret-manager", "CLI secret manager"],
  ["/dotenv-alternative", "Dotenv alternative"],
  ["/import-dotenv-into-sotto", "Import a .env file"],
  ["/compare-and-copy-environments", "Compare dev and staging"],
  ["/restore-sotto-secret-version", "Restore a secret version"],
  ["/ci-cd-secret-manager", "CI/CD secrets"],
  ["/sotto-github-actions", "GitHub Actions smoke test"],
  ["/ai-agent-secrets", "AI agent secrets"],
  ["/sotto-mcp-setup", "MCP Inspector"],
];

afterEach(() => {
  guidePages.splice(0, guidePages.length, ...originalPages);
});

function markup(html: string) {
  const root = document.createElement("div");
  root.innerHTML = html;
  return root;
}

function links(root: ParentNode, selector: string) {
  const nav = root.querySelector(selector);
  expect(nav).not.toBeNull();
  return Array.from(nav!.querySelectorAll("a"), (link) => [
    link.getAttribute("href"), link.textContent,
  ]);
}

async function landingSnapshot() {
  const plugin = config.plugins?.find(
    (entry) => entry && typeof entry === "object" && "name" in entry
      && entry.name === "sotto-seo-prerender",
  ) as Plugin;
  const transform = plugin.transformIndexHtml;
  if (typeof transform !== "function") throw new Error("missing SEO HTML transform");
  const result = await transform('<div id="root"></div>', {} as IndexHtmlTransformContext);
  if (typeof result !== "string") throw new Error("expected prerendered HTML");
  return result;
}

async function expectNavigation(expected: string[][]) {
  for (const html of [renderToStaticMarkup(<Landing />), await landingSnapshot()]) {
    const root = markup(html);
    expect(root.querySelector('header nav[aria-label="Site"] a[href="#guides"]')?.textContent)
      .toBe("Guides");
    expect(root.querySelector('#guides a[href="/help"]')?.textContent).toBe("Search the Sotto help centre");
    const directory = '#guides nav[aria-label="Guides"]';
    expect(links(root, directory)).toEqual(expected);
    expect(Array.from(root.querySelectorAll(`${directory} h3`), (heading) => heading.textContent))
      .toEqual(["Sharing", "Deployment", "Local development", "Automation"]);
    for (const group of root.querySelectorAll(`${directory} > div`)) {
      const topic = group.querySelector("h3")?.textContent;
      const urls = new Set(guidePages.filter((page) => page.topic === topic).map((page) => `/${page.slug}`));
      expect(links(group, "ul")).toEqual(expected.filter(([href]) => urls.has(href)));
    }
  }
  for (const page of guidePages) {
    expect(links(markup(snapshotFor(page)), 'footer nav[aria-label="Guides"]')).toEqual([
      ["/#guides", "All developer guides"],
      ["/help", "Help centre"],
      ["/#pricing", "Pricing"],
      ["https://github.com/getsotto/sotto", "GitHub"],
    ]);
  }
}

describe("central guide navigation", () => {
  it("sends installation links to the installers and keeps the quick start address", async () => {
    const origin = "https://docs.example.test";
    const ld = markup(landingJsonLd(origin, "1.0.0", false)).querySelector("script")!;
    const graph = JSON.parse(ld.textContent!)["@graph"] as Array<Record<string, unknown>>;
    const software = graph.find((item) => item["@id"] === origin + "/#software");
    expect(software?.installUrl).toBe(origin + "/#install");

    for (const html of [renderToStaticMarkup(<Landing />), await landingSnapshot()]) {
      const home = markup(html);
      expect(home.querySelectorAll("#install")).toHaveLength(1);
      const commands = Array.from(home.querySelectorAll("#install .install code"), (el) => el.textContent);
      expect(commands).toEqual([expect.stringContaining("install.sh"), expect.stringContaining("install.ps1")]);
      expect(home.querySelector("#start")?.textContent).toContain("sotto init");
    }
    for (const page of guidePages) {
      const guide = markup(snapshotFor(page));
      const buttons = guide.querySelectorAll(".cta-row a.primary");
      expect(buttons, page.slug).toHaveLength(2);
      for (const button of buttons) expect(button.getAttribute("href"), page.slug).toBe("/#install");
      if (page.slug === "cli-secret-manager") {
        expect(guideMarkdown(page, origin)).toContain(`[installation instructions](${origin}/#install)`);
      }
    }
  });

  it("preserves topic order, link order, short labels and the compact guide footer", async () => {
    await expectNavigation(originalLinks);
    const footerNav = 'footer nav[aria-label="Footer"]';
    const footer = links(markup(renderToStaticMarkup(<Landing />)), footerNav);
    expect(links(markup(await landingSnapshot()), footerNav)).toEqual(footer);
    expect(footer).toEqual([
      ["https://github.com/getsotto/sotto", "GitHub"],
      ["#open-source", "Contribute"],
      ["https://github.com/getsotto/sotto/releases", "Releases"],
      ["https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md", "Threat model"],
      ["https://github.com/getsotto/sotto/blob/main/SECURITY.md", "Security policy"],
      ["https://github.com/getsotto/sotto/blob/main/deploy/README.md", "Run your own"],
      ["/app", "Log in"],
    ]);
  });

  it("adds a guide at its central list position and escapes its label", async () => {
    const added = { ...originalPages[0], slug: "new-guide", navLabel: 'New <guide> & "tips"' };
    guidePages.splice(1, 0, added);
    await expectNavigation([
      originalLinks[0], ["/new-guide", added.navLabel], ...originalLinks.slice(1),
    ]);
  });

  it("removes links when a guide is removed", async () => {
    guidePages.splice(1, 1);
    await expectNavigation(originalLinks.filter((_, index) => index !== 1));
  });

  it("updates links and labels when a guide is renamed", async () => {
    const renamed = { ...originalPages[0], slug: "renamed-guide", navLabel: "Renamed guide" };
    guidePages[0] = renamed;
    await expectNavigation([["/renamed-guide", renamed.navLabel], ...originalLinks.slice(1)]);
  });
});
