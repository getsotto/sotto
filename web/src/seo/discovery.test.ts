import { spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { afterEach, describe, expect, it, vi } from "vitest";

import { publicOrigin, robotsTxt, seoSnapshot, sitemapXml } from "../../vite.config";
import { loadHelp } from "../../reference/catalogue";
import { helpHtml } from "../../reference/render";
import { guidePages, landingUpdated } from "./pages";
import { guideJsonLd, guideMarkdown, landingJsonLd, snapshotFor } from "./snapshot";

const origin = "https://docs.example.test";
const help = loadHelp();
const originalPages = [...guidePages];

afterEach(() => {
  guidePages.splice(0, guidePages.length, ...originalPages);
  vi.unstubAllEnvs();
});

function parse(html: string) {
  const root = document.createElement("div");
  root.innerHTML = html;
  return root;
}

function pageNode(html: string, type: string) {
  const script = parse(html).querySelector('script[type="application/ld+json"]')!;
  const graph = JSON.parse(script.textContent!)["@graph"] as Array<Record<string, unknown>>;
  return graph.find((entry) => entry["@type"] === type)!;
}

describe("public URL discovery", () => {
  it.each([
    ["cli-secret-manager", "compare-and-copy-environments"],
    ["cli-secret-manager", "restore-sotto-secret-version"],
    ["dotenv-alternative", "import-dotenv-into-sotto"],
    ["ci-cd-secret-manager", "sotto-github-actions"],
    ["ai-agent-secrets", "sotto-mcp-setup"],
  ])("connects %s to its worked example in HTML and Markdown", (parent, slug) => {
    const page = guidePages.find((item) => item.slug === slug)!;
    const topic = guidePages.find((item) => item.slug === parent)!;
    const home = parse(seoSnapshot(undefined, false));
    expect(home.querySelector(`#guides a[href="/${slug}"]`)?.textContent).toBe(page.navLabel);
    expect(parse(snapshotFor(topic)).querySelector(`a[href="/${slug}"]`)).not.toBeNull();
    expect(guideMarkdown(topic, origin)).toContain(`(${origin}/${slug})`);
    expect(guideMarkdown(page, origin)).toContain(`(${origin}/${parent})`);
    const code = page.example!.code;
    const blocks = Array.from(parse(snapshotFor(page)).querySelectorAll("pre code"));
    expect(blocks.map((block) => block.textContent)).toContain(code);
    expect(guideMarkdown(page, origin)).toContain("\n" + code + "\n");
  });

  it.skipIf(process.platform === "win32")("checks the local restore even when the shell has a token and a matching setting", () => {
    const page = guidePages.find((item) => item.slug === "restore-sotto-secret-version")!;
    const code = page.example!.code;
    const run = (sample: string) => spawnSync("/bin/sh", [], {
      input: `sotto() {
  [ "$1 $2 $3 $4" = "run --env dev --" ] || return 2
  [ -z "\${SOTTO_TOKEN+x}" ] || return 3
  shift 4
  if [ -n "$SAMPLE" ]; then export FEATURE_BANNER="$SAMPLE"; fi
  "$@"
}
${code}`,
      env: { PATH: "/usr/bin:/bin", SOTTO_TOKEN: "sample-only", FEATURE_BANNER: "blue-sample", SAMPLE: sample },
      encoding: "utf8", timeout: 5_000,
    });
    expect(run("")).toMatchObject({ status: 1, stdout: "", stderr: "" });
    expect(run("amber-sample")).toMatchObject({ status: 1, stdout: "", stderr: "" });
    expect(run("blue-sample")).toMatchObject({ status: 0, stdout: "restored\n", stderr: "" });
  });

  it("previews and confirms the same single setting without revealing values", () => {
    const page = guidePages.find((item) => item.slug === "compare-and-copy-environments")!;
    const preview = page.terminal.filter((line) => line.kind === "cmd").map((line) => line.text);
    const copy = "sotto env copy dev staging --only FEATURE_BANNER";
    expect(preview.filter((line) => line.includes("env copy"))).toEqual([copy]);
    expect(preview.join("\n")).not.toMatch(/--confirm|--reveal/);
    const apply = page.example!.code;
    expect(apply.split("\n")[0]).toBe(copy + " --confirm &&");
    expect(apply.match(/\benv copy\b/g)).toHaveLength(1);
    expect(apply).not.toContain("--reveal");
  });

  it.skipIf(process.platform === "win32").each([
    ["cli-secret-manager", "check"],
    ["share-api-keys-securely", "pull"],
  ])("keeps the %s staging check local and stops when setup fails", (slug, setup) => {
    const code = guidePages.find((item) => item.slug === slug)!.example!.code;
    const run = (exit: string, server = "") => spawnSync("/bin/sh", [], {
      input: `sotto() {
  if [ "$1" = pull ] && [ -n "$SOTTO_SERVER" ]; then return 4; fi
  if [ "$1" = "$SETUP" ]; then return "$SETUP_STATUS"; fi
  [ "$1 $2 $3 $4" = "run --env staging --" ] || return 2
  [ -z "\${SOTTO_TOKEN+x}" ] || return 3
  echo started
}
${code}`,
      env: { PATH: "/usr/bin:/bin", SOTTO_TOKEN: "sample-only", SOTTO_SERVER: server, SETUP: setup, SETUP_STATUS: exit },
      encoding: "utf8", timeout: 5_000,
    });
    expect(run("7")).toMatchObject({ status: 7, stdout: "", stderr: "" });
    expect(run("0")).toMatchObject({ status: 0, stdout: "started\n", stderr: "" });
    if (setup === "pull") {
      expect(run("0", "https://server.example.test")).toMatchObject({
        status: 1, stdout: "", stderr: expect.stringContaining("SOTTO_SERVER"),
      });
    }
  });

  it.skipIf(process.platform === "win32")("stops the import example on write, import or verification failure", () => {
    const code = guidePages.find((item) => item.slug === "import-dotenv-into-sotto")!.example!.code;
    const cwd = mkdtempSync(join(tmpdir(), "sotto-guide-"));
    try {
      // A successful run can see values from a previous import. It must never mask an earlier error.
      writeFileSync(join(cwd, "sotto"), `#!/bin/sh
echo "$1" >> calls
case "$1" in
  import) exit "$IMPORT_STATUS" ;;
  run) [ -z "\${SOTTO_TOKEN+x}" ] || exit 3; exit "$RUN_STATUS" ;;
esac
`, { mode: 0o700 });
      const run = (importStatus: string, runStatus: string) => {
        writeFileSync(join(cwd, "calls"), "");
        const result = spawnSync("/bin/sh", [], {
          cwd, input: code, encoding: "utf8", timeout: 5_000,
          env: { PATH: cwd + ":/usr/bin:/bin", SOTTO_TOKEN: "sample-only", IMPORT_STATUS: importStatus, RUN_STATUS: runStatus },
        });
        return { status: result.status, calls: readFileSync(join(cwd, "calls"), "utf8").trim() };
      };
      expect(run("7", "0")).toEqual({ status: 7, calls: "import" });
      expect(run("0", "8")).toEqual({ status: 8, calls: "import\nls\nls\nrun" });
      unlinkSync(join(cwd, ".env.staging"));
      mkdirSync(join(cwd, ".env.staging"));
      const failedWrite = run("0", "0");
      expect(failedWrite.status).toBeGreaterThan(0);
      expect(failedWrite.calls).toBe("");
    } finally {
      rmSync(cwd, { recursive: true, force: true });
    }
  });

  it("shows the same Bash that the GitHub Actions example runs", () => {
    const file = resolve(import.meta.dirname, "../../../examples/github-actions/sotto-smoke.yml");
    const workflow = readFileSync(file, "utf8").replaceAll("\r\n", "\n");
    const tutorial = guidePages.find((item) => item.slug === "sotto-github-actions")!;
    const step = tutorial.example!.code.split("\n").map((line) => "          " + line).join("\n");
    expect(workflow).toContain("        run: |\n" + step + "\n");
    expect(tutorial.ctaSecondary.href).toMatch(
      /^https:\/\/github\.com\/getsotto\/sotto\/blob\/[\da-f]{40}\/examples\/github-actions\/sotto-smoke\.yml$/,
    );
    expect(tutorial.citations).toContain(tutorial.ctaSecondary.href);
  });

  it("uses a normalised origin for every deployment", () => {
    vi.stubEnv("SOTTO_PUBLIC_URL", " https://DOCS.example.test:443/ ");
    expect(publicOrigin()).toBe(origin);
    vi.stubEnv("SOTTO_PUBLIC_URL", "http://localhost:4173");
    expect(publicOrigin()).toBe("http://localhost:4173");
    for (const invalid of ["", "file:///tmp", "https://user@host", "https://host/path",
      "https://host?query", "https://host#fragment", "https://host&other"]) {
      vi.stubEnv("SOTTO_PUBLIC_URL", invalid);
      expect(() => publicOrigin(), invalid).toThrow();
    }
  });

  it("lists every canonical page exactly once with the same editorial date across formats", () => {
    const doc = new DOMParser().parseFromString(sitemapXml(origin), "application/xml");
    const entries = Array.from(doc.querySelectorAll("url"), (node) => [
      node.querySelector("loc")?.textContent,
      node.querySelector("lastmod")?.textContent,
    ]);
    expect(entries).toEqual([
      [origin + "/", landingUpdated],
      ...guidePages.map((page) => [origin + "/" + page.slug, page.updated]),
      ...Array.from(help.pages.keys(), (slug) => [origin + "/" + slug, undefined]),
    ]);
    const home = pageNode(landingJsonLd(origin, "1.0.0", false), "WebPage");
    expect(home.dateModified).toBe(landingUpdated);
    for (const page of guidePages) {
      const article = pageNode(guideJsonLd(page, origin), "TechArticle");
      expect(article.url).toBe(origin + "/" + page.slug);
      expect(article.dateModified).toBe(page.updated);
      const time = parse(snapshotFor(page)).querySelector("time");
      expect(time?.getAttribute("datetime")).toBe(page.updated);
      const markdown = guideMarkdown(page, origin);
      expect(markdown).toContain("Canonical URL: " + article.url);
      if (page.updated) expect(markdown).toContain("Updated: " + page.updated);
    }
  });

  it("omits unknown dates and fails the build for duplicates or impossible dates", () => {
    const unknown = { ...guidePages[0], updated: undefined };
    guidePages[0] = unknown;
    const xml = sitemapXml(origin);
    const doc = new DOMParser().parseFromString(xml, "application/xml");
    expect(doc.querySelectorAll("url")[1].querySelector("lastmod")).toBeNull();
    expect(pageNode(guideJsonLd(unknown, origin), "TechArticle")).not.toHaveProperty("dateModified");
    expect(guideMarkdown(unknown, origin)).not.toContain("- Updated:");
    expect(parse(snapshotFor(unknown)).querySelector("time")).toBeNull();
    guidePages[0] = { ...unknown, updated: "2026-02-30" };
    expect(() => sitemapXml(origin)).toThrow("Invalid modification date");
    for (const slug of ["index", "", "example.html", "bogus/path", guidePages[1].slug]) {
      guidePages[0] = { ...unknown, slug };
      expect(() => sitemapXml(origin), slug).toThrow("sitemap slug");
    }
  });

  it("keeps each crawler’s private exclusions clear of public pages", () => {
    const groups = robotsTxt(origin).split("User-agent: ").slice(1);
    expect(groups.length).toBeGreaterThan(1);
    for (const group of groups) {
      const denied = [...group.matchAll(/^Disallow: (.+)$/gm)].map((match) => match[1]);
      expect(denied).toEqual(expect.arrayContaining([
        "/s/", "/app", "/cloud", "/auth", "/account", "/server/info", "/webhooks", "/integrations",
      ]));
      for (const slug of ["", "sitemap.xml", "llms.txt", "index.md", ...guidePages.map((p) => p.slug), ...help.pages.keys()]) {
        expect(denied.some((path) => ("/" + slug).startsWith(path)), slug).toBe(false);
      }
    }
  });

  it("links every guide from relevant prose and resolves internal links and anchors", () => {
    const pages = new Map([["/", parse(seoSnapshot(undefined, false))]]);
    for (const page of guidePages) pages.set("/" + page.slug, parse(snapshotFor(page)));
    const linked = new Set<string>();
    for (const [path, root] of pages) {
      for (const link of root.querySelectorAll("a[href]")) {
        const url = new URL(link.getAttribute("href")!, origin + path);
        if (url.origin !== origin || ["/app", "/cloud"].includes(url.pathname)) continue;
        const helpPage = help.pages.get(url.pathname.slice(1));
        const target = helpPage ? parse(helpHtml(helpPage, help.sections, origin, "")) : pages.get(url.pathname);
        expect(target, path + " links to " + url.href).toBeDefined();
        if (url.hash) expect(target!.querySelector(url.hash), url.href).not.toBeNull();
        if (url.pathname !== path && !link.closest("nav, footer, .cta-row")) linked.add(url.pathname);
      }
    }
    for (const page of guidePages) {
      expect(linked.has("/" + page.slug), page.slug).toBe(true);
    }
  });
});
