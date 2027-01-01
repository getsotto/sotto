import { expect, test } from "@playwright/test";
import { guidePages } from "../src/seo/pages";
import {
  fixture,
  loginAndUnlock,
  selectOwnerOrganisation,
  unlockCurrentPage,
} from "./funnel-helpers";

const shareEnvHeading = "How to share .env files with your team";
const shareEnvFaq = "Do I have to delete my .env file?";
const topicOrder = ["Sharing", "Deployment", "Local development", "Automation"];

for (const javaScriptEnabled of [true, false]) {
  const scripting = javaScriptEnabled ? "on" : "off";

  test.describe(`public pages with scripting ${scripting}`, () => {
    test.use({ javaScriptEnabled, isMobile: true, viewport: { width: 320, height: 640 } });

    test("guide navigation and public pages fit a narrow viewport", async ({ page }) => {
      const expectNoOverflow = async (path: string) => {
        const widths = await page.evaluate(() => ({
          viewport: window.innerWidth,
          document: document.documentElement.scrollWidth,
          body: document.body.scrollWidth,
        }));
        expect(widths.viewport, path).toBe(320);
        expect(Math.max(widths.document, widths.body), path).toBeLessThanOrEqual(320);
      };
      const readLinks = (nav: import("@playwright/test").Locator) =>
        nav.locator("a").evaluateAll((anchors) => anchors.map((anchor) => ({
          href: anchor.getAttribute("href"), label: anchor.textContent,
        })));

      await page.goto("/");
      // The static copy button is disabled. Wait for React when scripting is on.
      if (javaScriptEnabled) {
        await expect(
          page
            .locator(".install")
            .first()
            .getByRole("button", { name: "Copy macOS/Linux install command", exact: true }),
        ).toBeEnabled();
      }
      await expect(page.getByRole("navigation", { name: "Site", exact: true })
        .getByRole("link", { name: "Guides", exact: true })).toHaveAttribute("href", "#guides");
      const directory = page.locator("#guides");
      await expect(directory.getByRole("heading", { level: 2, name: "Developer guides" })).toBeVisible();
      const nav = directory.getByRole("navigation", { name: "Guides", exact: true });
      await expect(nav.getByRole("heading", { level: 3 })).toHaveText(topicOrder);
      for (const topic of topicOrder) {
        const group = nav.locator(":scope > div").filter({
          has: page.getByRole("heading", { level: 3, name: topic, exact: true }),
        });
        expect(await readLinks(group)).toEqual(guidePages
          .filter((guide) => guide.topic === topic)
          .map((guide) => ({ href: `/${guide.slug}`, label: guide.navLabel })));
      }
      await expect(nav.getByRole("link")).toHaveCount(guidePages.length);
      await expectNoOverflow("/");

      for (const guide of guidePages) {
        const path = `/${guide.slug}`;
        await page.goto(path);
        const heading = guide.slug === "share-env-files" ? shareEnvHeading : guide.h1;
        await expect(page.getByRole("heading", { level: 1, name: heading, exact: true })).toBeVisible();
        const footer = page.locator("footer").getByRole("navigation", { name: "Guides", exact: true });
        expect(await readLinks(footer)).toEqual([
          { href: "/#guides", label: "All developer guides" },
          { href: "/help", label: "Help centre" },
          { href: "/#pricing", label: "Pricing" },
          { href: "https://github.com/getsotto/sotto", label: "GitHub" },
        ]);
        if (guide.updated) {
          const date = page.locator("main time");
          expect(guide.updated).toMatch(/^\d{4}-\d{2}-\d{2}$/);
          expect(new Date(guide.updated).toISOString().slice(0, 10)).toBe(guide.updated);
          await expect(date).toHaveAttribute("datetime", guide.updated);
          await expect(date).toHaveText(guide.updated);
          await expect(date).toBeVisible();
        }
        if (guide.example) {
          expect(guide.example.code.trim()).not.toBe("");
          const example = page.locator("main section").filter({
            has: page.getByRole("heading", { level: 2, name: guide.example.title, exact: true }),
          });
          const code = example.locator("pre > code");
          await expect(code).toBeVisible();
          expect(await code.textContent()).toBe(guide.example.code);
          if (guide.slug === "share-env-files") {
            await expect(example.getByRole("link", { name: "Sotto CLI", exact: true }))
              .toHaveAttribute("href", "/cli-secret-manager");
          }
        }
        await expectNoOverflow(path);
      }

      await page.getByRole("link", { name: "All developer guides", exact: true }).click();
      await expect(page).toHaveURL(/\/#guides$/);
      await expect(directory).toBeVisible();
    });

    test("help works in five languages with a keyboard and without the application", async ({ page }) => {
      await page.goto("/");
      await page.locator('#guides a[href="/help"]').click();
      await expect(page).toHaveURL(/\/help$/);
      const search = page.getByRole("searchbox");
      const group = page.locator("section").filter({ has: page.locator('h2 a[href="/help-environments"]') });
      const toggle = group.locator("summary");
      await toggle.focus();
      await page.keyboard.press("Enter");
      const answer = group.locator('a[href="/help-environments-inspect-effective-environment"]');
      await expect(answer).toBeVisible();
      if (javaScriptEnabled) {
        await search.fill("a-term-with-no-matches");
        await expect(page.getByRole("status")).toContainText("No matches");
        await expect(group).toBeHidden();
        await search.fill("SOTTO env current");
        await expect(answer).toBeVisible();
        await expect(page.locator('section:visible h2 a[href="/help-setup"]')).toHaveCount(0);
        await expect(page).toHaveURL(/\/help$/);
        await search.clear();
        await expect(answer).toBeVisible();
      } else {
        await expect(search).toBeHidden();
      }
      await answer.click();
      for (const tag of ["en", "de", "es", "fr", "pt-BR"]) {
        await page.locator(`header a[hreflang="${tag}"]`).click();
        await expect(page.locator("html")).toHaveAttribute("lang", tag);
        await expect(page.locator("main pre code")).toHaveText("sotto env current");
        await expect(page.locator("h1")).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
      }
      await page.locator('nav.path a[href="/help-pt-br-environments"]').click();
      await expect(page.locator("main li a")).toHaveCount(19);
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
    });

    test("guide aliases reach the canonical page and an unknown route returns 404", async ({ page }) => {
      for (const alias of ["/share-env-files/", "/share-env-files.html"]) {
        const response = await page.goto(alias);
        expect(response?.status(), alias).toBe(200);
        await expect(page).toHaveURL(/\/share-env-files$/);
        await expect(page.getByRole("heading", { level: 1, name: shareEnvHeading, exact: true })).toBeVisible();
        await expect(page.getByText(shareEnvFaq, { exact: true })).toBeVisible();
        await expect(page.getByRole("heading", { name: "Stop Slacking your .env files." })).toHaveCount(0);
        await expect(page.locator('link[rel="canonical"]')).toHaveAttribute("href", /\/share-env-files$/);
      }

      const response = await page.goto("/definitely-not-a-guide/");
      expect(response?.status()).toBe(404);
      await expect(page).toHaveURL(/\/definitely-not-a-guide\/$/);
      await expect(page.getByRole("heading", { name: "Stop Slacking your .env files." })).toHaveCount(0);
    });
  });
}

async function routeAuthenticatedMissingAccount(page: import("@playwright/test").Page) {
  await page.route("**/auth/me", (route) =>
    route.fulfill({ status: 200, contentType: "application/json", body: JSON.stringify({ user_id: "setup-user" }) }),
  );
  await page.route("**/account", (route) => route.fulfill({ status: 404, body: "" }));
}

test("missing account setup retry failure stays actionable", async ({ page }) => {
  await routeAuthenticatedMissingAccount(page);
  await page.goto("/app");
  await expect(page.getByRole("heading", { name: "Finish setting up Sotto" })).toBeVisible();

  await page.unroute("**/account");
  await page.route("**/account", (route) => route.fulfill({ status: 503, body: "" }));
  await page.getByRole("button", { name: "Check setup again" }).click();

  await expect(page.getByRole("heading", { name: "Finish setting up Sotto" })).toBeVisible();
  await expect(page.getByRole("alert")).toContainText("server error (503)");
});

test("missing account setup can log out", async ({ page }) => {
  await routeAuthenticatedMissingAccount(page);
  await page.route("**/auth/logout", (route) => route.fulfill({ status: 200, body: "" }));
  await page.goto("/app");
  await page.getByRole("button", { name: "Log out" }).click();
  await expect(page.getByRole("button", { name: "Log in with GitHub" })).toBeVisible();
});

test("missing account setup retry is keyboard accessible", async ({ page }) => {
  await routeAuthenticatedMissingAccount(page);
  await page.goto("/app");
  const retry = page.getByRole("button", { name: "Check setup again" });
  await retry.focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("alert")).toContainText("Account setup is not published yet.");
});

test("missing account setup fits a narrow mobile viewport", async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await routeAuthenticatedMissingAccount(page);
  await page.goto("/app");
  await expect(page.getByRole("heading", { name: "Finish setting up Sotto" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Check setup again" })).toBeVisible();
  const overflows = await page.evaluate(() => document.documentElement.scrollWidth > window.innerWidth);
  expect(overflows).toBe(false);
});

// The funnel regression suite (Launch gate 4): login → unlock → TeamPanel invite → Upgrade →
// checkout handoff → return. See docs/OUTREACH.md and
// docs/adr/0001-continuous-deploy-during-launch-waves.md for why this suite exists, and
// e2e/README.md for how to run it locally. Asserts on observable UI state only - text, URL,
// visible elements - never component internals.

// An unreachable server must say so in words a worried person can act on. The browser's own
// "Failed to fetch" reads like the data failed rather than the connection, which in a secrets
// manager is the difference between an inconvenience and a catastrophe.
test("an unreachable server says so, rather than showing the browser's wording", async ({
  page,
}) => {
  // Fail the request at the network layer, which is what a stopped server looks like from here.
  // An HTTP error would not do: fetch resolves for those, and it is the rejection path being
  // tested.
  await page.route("**/auth/me", (route) => route.abort("connectionrefused"));

  await page.goto("/app");

  await expect(page.getByText(/could not reach the server/i)).toBeVisible();
  await expect(page.getByText(/says nothing about your data/i)).toBeVisible();
  await expect(page.getByText(/failed to fetch/i)).toHaveCount(0);
});

test("a body the app cannot read is not blamed on the network", async ({ page }) => {
  // Headers arrive and the body is nonsense. `fetch` has already resolved by then, so this
  // rejects in the body read rather than in the request, which is the half the wrapper was
  // extended to cover.
  //
  // It asserts the *other* branch of that wrapper, deliberately. A body that is present but
  // malformed is the server misbehaving, and telling somebody their connection failed would
  // send them to check their wifi over a server bug. A genuine mid-stream disconnect takes the
  // same wrapper and reports as unreachable; Playwright's routing cannot cut a response short
  // once it has begun, so that half is not reachable from here.
  await page.route("**/auth/me", async (route) => {
    await route.fulfill({
      status: 200,
      headers: { "content-type": "application/json" },
      body: '{"user_id": "trunc',
    });
  });

  await page.goto("/app");

  await expect(page.getByText(/could not read/i)).toBeVisible();
  await expect(page.getByText(/failed to fetch/i)).toHaveCount(0);
  await expect(page.getByText(/unexpected end of json/i)).toHaveCount(0);
});

test("an account with no synced projects shows project guidance", async ({ page }) => {
  await page.route("**/projects", async (route) => {
    if (route.request().method() !== "GET") return route.continue();
    await route.fulfill({ status: 200, contentType: "application/json", body: "[]" });
  });
  await loginAndUnlock(page);
  await expect(page.getByText(/No synced projects are available for this account/)).toBeVisible();
  await expect(page.getByText("sotto push")).toBeVisible();
});

test("a selected project with no environments explains what is missing", async ({ page }) => {
  await page.route("**/projects/*/environments", async (route) => {
    if (route.request().method() !== "GET") return route.continue();
    await route.fulfill({ status: 200, contentType: "application/json", body: "[]" });
  });
  await loginAndUnlock(page);
  await page.getByRole("button", { name: new RegExp(fixture.project_name) }).first().click();
  await expect(page.getByText("No environments are available in this project.")).toBeVisible();
});

test("a populated vault does not show empty-state guidance", async ({ page }) => {
  await loginAndUnlock(page);
  const project = page.getByRole("button", { name: new RegExp(fixture.project_name) }).first();
  await expect(project).toBeVisible();
  await expect(page.getByText(/No synced projects are available for this account/)).toHaveCount(0);
  await project.click();
  const environments = page
    .getByRole("heading", { name: "Environments" })
    .locator("xpath=following-sibling::ul[1]");
  await expect(environments.getByRole("button").first()).toBeVisible();
  await expect(page.getByText("No environments are available in this project.")).toHaveCount(0);
});

test("login, unlock, invite, and checkout", async ({ page }) => {
  await loginAndUnlock(page);

  // The seeded project is visible - proves the browser decrypted real, server-synced data, not
  // just that the unlock form accepted input.
  await expect(page.getByRole("button", { name: new RegExp(fixture.project_name) })).toBeVisible();

  await selectOwnerOrganisation(page);

  // The member row (keyed by user id, not email - TeamPanel renders `m.userId`) has no
  // "no keys yet" marker: the invitee's public key (pushed by the seed fixture) resolved, so the
  // org-key grant went through cleanly, not just the bare invite. Reusing an existing row makes a
  // CI retry safe if the first attempt completed the invite before a later assertion failed.
  // Wait for the member fetch to settle before deciding whether the row already exists; otherwise
  // a retry can mistake the loading state for an absent invite and submit a duplicate.
  const memberLoading = page
    .getByRole("heading", { name: /^Members of/ })
    .locator("xpath=following-sibling::p[normalize-space()='Loading…']");
  await expect(memberLoading).toHaveCount(0);
  const membersList = page
    .getByRole("heading", { name: /^Members of/ })
    .locator("xpath=following-sibling::ul[1]");
  const invitedRow = membersList
    .getByRole("listitem")
    .filter({ hasText: fixture.invitee_user_id });
  if (!(await invitedRow.isVisible().catch(() => false))) {
    await page.getByLabel("Invite by email").fill(fixture.invitee_email);
    await page.getByRole("button", { name: "Invite" }).click();
    await expect(
      page.getByText(`invited ${fixture.invitee_email}`, { exact: false }),
    ).toBeVisible();
  }
  await expect(invitedRow).toBeVisible();
  await expect(invitedRow).not.toContainText("no keys yet");

  // The seeded organisation is still free because the test billing adapter does not emit a
  // webhook. That keeps the Team upgrade control available for the rest of this linear funnel.
  const upgrade = page.getByRole("button", { name: "Upgrade to Team" });
  await expect(upgrade).toBeVisible();
  await Promise.all([page.waitForURL(/\/e2e\/billing\/checkout/), upgrade.click()]);
  await page.getByRole("link", { name: "Complete payment" }).click();

  await page.waitForURL(/billing=success/);
  await unlockCurrentPage(page);
  await expect(page.getByText("Payment received.")).toBeVisible();
});

test("checkout cancelled return is handled", async ({ page }) => {
  await loginAndUnlock(page);
  await selectOwnerOrganisation(page);
  const upgrade = page.getByRole("button", { name: "Upgrade to Team" });
  await expect(upgrade).toBeVisible();
  await Promise.all([page.waitForURL(/\/e2e\/billing\/checkout/), upgrade.click()]);
  await page.getByRole("link", { name: "Cancel payment" }).click();

  await page.waitForURL(/billing=cancelled/);
  await unlockCurrentPage(page);
  await expect(page.getByText("Checkout cancelled. Nothing was charged.")).toBeVisible();
  // The consumed `billing` param is stripped so a reload doesn't repeat the banner.
  await expect(page).not.toHaveURL(/billing=cancelled/);
});

test("landing page offers a star and a contributor path", async ({ page }) => {
  await page.route("**/community", async (route) => {
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({
        stars: 12,
        forks: 3,
        repo_url: "https://github.com/getsotto/sotto",
        contributor_count: 2,
        contributors: [
          { login: "alice", html_url: "https://github.com/alice", contributions: 8 },
          { login: "bob", html_url: "https://github.com/bob", contributions: 2 },
        ],
      }),
    });
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Open source" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Star on GitHub" })).toHaveAttribute(
    "href",
    "https://github.com/getsotto/sotto",
  );
  await expect(page.getByRole("link", { name: "Good first issues" })).toBeVisible();
  await expect(page.getByRole("link", { name: "Contributing" })).toBeVisible();
  await expect(page.getByText("12 stars · 3 forks · 2 contributors")).toBeVisible();
  await expect(page.getByRole("link", { name: "alice" })).toHaveAttribute(
    "href",
    "https://github.com/alice",
  );
  await expect(page.getByRole("link", { name: "bob" })).toHaveAttribute(
    "href",
    "https://github.com/bob",
  );
});

// The install-copy controls work without an account; stub only the browser clipboard.
const installCopyFailure = "Copy failed. Select the command above and copy it manually.";
const installCommands = [
  {
    label: "Copy macOS/Linux install command",
    text: "curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh",
  },
  {
    label: "Copy Windows PowerShell install command",
    text: "irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex",
  },
];

test("landing install copy succeeds for both commands and resets", async ({ page }) => {
  await page.addInitScript(() => {
    let copiedText = "";
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: async (text: string) => { copiedText = text; },
        readText: async () => copiedText,
      },
    });
  });
  await page.goto("/");
  for (const command of installCommands) {
    const copy = page.getByRole("button", { name: command.label, exact: true });
    await copy.click();
    await expect(page.getByRole("button", {
      name: command.label.replace(/^Copy /, "Copied "),
      exact: true,
    })).toBeVisible();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(command.text);
    await expect(copy).toBeVisible({ timeout: 5000 });
  }
  await expect(page.getByRole("alert")).toHaveCount(0);
});

for (const unavailable of [false, true]) {
  test(`landing install copy explains ${unavailable ? "an unavailable clipboard" : "a rejected write"}`, async ({ page }) => {
    const errors: string[] = [];
    page.on("pageerror", (error) => errors.push(error.message));
    await page.setViewportSize({ width: 320, height: 640 });
    await page.addInitScript((missing) => {
      Object.defineProperty(navigator, "clipboard", {
        configurable: true,
        value: missing ? undefined : {
          writeText: async () => { throw new Error("clipboard permission denied"); },
        },
      });
    }, unavailable);
    await page.goto("/");
    const command = installCommands[unavailable ? 1 : 0];
    const copy = page.getByRole("button", { name: command.label, exact: true });
    await copy.click();
    const alert = page.getByRole("alert");
    const code = page.getByText(command.text, { exact: true });
    await expect(alert).toHaveText(installCopyFailure);
    await expect(code).toBeVisible();
    await expect(copy).toBeEnabled();
    // The message belongs below both controls, not in the row that holds the command.
    const alertBox = (await alert.boundingBox())!;
    const codeBox = (await code.boundingBox())!;
    const copyBox = (await copy.boundingBox())!;
    expect(alertBox.y).toBeGreaterThanOrEqual(Math.max(
      codeBox.y + codeBox.height,
      copyBox.y + copyBox.height,
    ));
    await expect(page.getByRole("button", { name: /^Copied / })).toHaveCount(0);
    expect(errors).toEqual([]);
  });
}

test("landing install copy clears failure feedback on a successful retry", async ({ page }) => {
  const errors: string[] = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.addInitScript(() => {
    let attempts = 0;
    let copiedText = "";
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: {
        writeText: async (text: string) => {
          if (++attempts === 1) throw new Error("clipboard permission denied");
          copiedText = text;
        },
        readText: async () => copiedText,
      },
    });
  });
  await page.goto("/");
  const command = installCommands[0];
  const copy = page.getByRole("button", { name: command.label, exact: true });
  await copy.click();
  await expect(page.getByRole("alert")).toHaveText(installCopyFailure);
  await copy.click();
  await expect(page.getByRole("button", { name: "Copied macOS/Linux install command" })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(command.text);
  expect(errors).toEqual([]);
});

// Deletion is opt-in per deployment and the repository defaults keep it off, so a build made
// without `VITE_ORGANISATION_DELETION_ENABLED=true` must never show a destructive control. This
// suite builds with those defaults, which is what makes it the regression test for them.
test("organisation deletion stays disabled in a default build", async ({ page }) => {
  await loginAndUnlock(page);
  await selectOwnerOrganisation(page);

  await expect(page.getByRole("heading", { name: "Delete organisation" })).toBeVisible();
  await expect(
    page.getByText("Deletion controls are not enabled on this server yet.", { exact: true }),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: "Request deletion" })).toHaveCount(0);
});

// The snapshot gate: web/vite.config.ts inlines a static copy of the landing page into the
// built index.html for crawlers and visitors without scripting. With scripting off React
// never runs, so every assertion below reads the snapshot alone - a regression that empties
// or drifts it fails here, not in production.
test.describe("landing page prerender (no scripting)", () => {
  test.use({ javaScriptEnabled: false });

  test("crawlers and no-scripting visitors get the landing copy", async ({ page }) => {
    await page.goto("/");
    await expect(
      page.getByRole("heading", { name: "Stop Slacking your .env files." }),
    ).toBeVisible();
    await expect(page.getByText("curl -fsSL", { exact: false })).toBeVisible();
    await expect(page.getByRole("heading", { name: "How it works" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Should you trust this?" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Pricing" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Open source" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Get started" })).toBeVisible();
    // Terminal transcript and quickstart, one unique line each.
    await expect(
      page.getByText("share link (acme-api/dev) - burns after 1 view(s):", { exact: false }),
    ).toBeVisible();
    await expect(page.getByText("sotto login && sotto push", { exact: false })).toBeVisible();
    // Discovery metadata ships in the static head.
    await expect(page.locator('link[rel="canonical"]')).toHaveAttribute("href", /.+\/$/);
  });

  test("a configured status link reaches the snapshot, not just the React footer", async ({
    page,
  }) => {
    // The snapshot must stay text-identical to what <Landing> renders for the same content, so
    // a link that only one of them carries is cloaking, not a missing feature. It agrees
    // trivially when the variable is unset, which is why the e2e build sets it.
    await page.goto("/");
    await expect(page.getByRole("link", { name: "Status" })).toHaveAttribute(
      "href",
      "https://status.example.test",
    );
  });

  // One entry per canonical guide URL. With scripting off, only the prerendered copy can
  // satisfy these assertions. Head
  // tags come from `guidePages`: an exact title/description match fails if a guide kept the
  // homepage values (`Sotto: end-to-end encrypted secret sync` / the landing description).
  for (const guide of guidePages) {
    test(`${guide.slug} serves its own prerendered page`, async ({ page }) => {
      await page.goto(`/${guide.slug}`);
      await expect(page.getByRole("heading", { name: guide.h1, exact: true })).toBeVisible();
      await expect(page.getByText(guide.faqs[0].q, { exact: false })).toBeVisible();

      const canonical = page.locator('link[rel="canonical"]');
      await expect(canonical).toHaveCount(1);
      const canonicalHref = await canonical.getAttribute("href");
      expect(canonicalHref).toBeTruthy();
      const canonicalUrl = new URL(canonicalHref!);
      expect(canonicalUrl.pathname).toBe(`/${guide.slug}`);
      expect(canonicalUrl.search).toBe("");
      expect(canonicalUrl.hash).toBe("");

      await expect(page.locator("head title")).toHaveCount(1);
      await expect(page).toHaveTitle(guide.tabTitle);

      const description = page.locator('meta[name="description"]');
      await expect(description).toHaveCount(1);
      await expect(description).toHaveAttribute("content", guide.description);

      const ogUrl = page.locator('meta[property="og:url"]');
      await expect(ogUrl).toHaveCount(1);
      await expect(ogUrl).toHaveAttribute("content", canonicalHref!);
      await expect(page.locator('meta[property="og:title"]')).toHaveCount(1);
      await expect(page.locator('meta[property="og:title"]')).toHaveAttribute("content", guide.tabTitle);
      await expect(page.locator('meta[property="og:description"]')).toHaveCount(1);
      await expect(page.locator('meta[property="og:description"]')).toHaveAttribute(
        "content",
        guide.description,
      );

      await expect(page.locator('meta[name="twitter:title"]')).toHaveCount(1);
      await expect(page.locator('meta[name="twitter:title"]')).toHaveAttribute("content", guide.tabTitle);
      await expect(page.locator('meta[name="twitter:description"]')).toHaveCount(1);
      await expect(page.locator('meta[name="twitter:description"]')).toHaveAttribute(
        "content",
        guide.description,
      );
    });
  }
});

test("the status link survives React replacing the snapshot", async ({ page }) => {
  // Scripting on: React discards the prerendered markup and renders its own. Both paths have to
  // end up in the same place, which is the whole point of the snapshot contract.
  await page.goto("/");
  await expect(page.getByRole("link", { name: "Status" })).toHaveAttribute(
    "href",
    "https://status.example.test",
  );
});

test("only published pages and application routes serve HTML", async ({ request }) => {
  const origin = new URL((await request.get("/")).url()).origin;
  for (const path of ["//", "//share-env-files", "//share-env-files.md",
    "/help-missing", "/help-missing.md", "/help-vault.html/", "/help-es-vault.md/",
    "/missing", "/missing/", "/missing.html", "/missing.md", "/assets/missing.js",
    "/app/missing", "/s/one/two", "/index.html/", "/share-env-files.html/", "/share-env-files.md/"]) {
    const response = await request.get(origin + path, { maxRedirects: 0 });
    expect(response.status(), path).toBe(404);
    expect(await response.text(), path).not.toContain('class="landing"');
  }
  for (const path of ["/app/", "/cloud", "/auth/callback", "/s/test/", "/app/orgs/acme/members",
    "/app/orgs/acme/environments/dev"]) {
    const response = await request.get(path, { maxRedirects: 0 });
    expect(response.status(), path).toBe(200);
    expect(response.headers()["x-robots-tag"], path).toContain("noindex");
  }
});

test("each HTML alias redirects once and preserves the query string", async ({ request }) => {
  const query = "?source=release%20notes&n=1&n=%2F";
  const canonical = await request.get("/share-env-files" + query, { maxRedirects: 0 });
  expect(canonical.status()).toBe(200);
  for (const path of ["/%73hare-env-files", "/share%2Denv-files", "/share-env-files%2F",
    "/%73hare-env-files.html", "/share-env-files%2ehtml"]) {
    const response = await request.get(path + query, { maxRedirects: 0 });
    expect(response.status(), path).toBe(301);
    expect(response.headers().location).toBe("/share-env-files" + query);
  }
  const malformed = await request.get("/%zz", { maxRedirects: 0 });
  expect(malformed.status()).toBe(400);
  for (const path of ["/index", "/index.html", "/index/", "/%69ndex.html"]) {
    const response = await request.get(path + query, { maxRedirects: 0 });
    expect(response.status(), path).toBe(301);
    expect(response.headers().location).toBe(`/${query}`);
  }
  for (const { slug } of [...guidePages, { slug: "help" }, { slug: "help-es-vault" },
    { slug: "help-de-environments-inspect-effective-environment" }]) {
    for (const suffix of ["/", ".html"]) {
      const response = await request.get(`/${slug}${suffix}${query}`, { maxRedirects: 0 });
      expect(response.status(), slug).toBe(301);
      expect(response.headers().location).toBe(`/${slug}${query}`);
    }
  }
});

test("a revealed secret can be hidden and revealed again", async ({ page }) => {
  await loginAndUnlock(page);
  const project = page
    .getByRole("button", { name: new RegExp(fixture.project_name) })
    .first();
  await project.click();
  const envButton = page
    .getByRole("heading", { name: "Environments" })
    .locator("xpath=following-sibling::ul[1]")
    .getByRole("button")
    .first();
  await envButton.click();
  const secretButton = page.getByRole("button", { name: fixture.secret_name });
  await secretButton.click();
  await expect(page.locator("textarea.secret-value")).toHaveValue(fixture.secret_value);

  await page.getByRole("button", { name: "Hide secret" }).press("Enter");
  await expect(page.locator("textarea.secret-value")).toHaveCount(0);
  await expect(
    page.getByLabel("Share link (burns after one view):"),
  ).toHaveCount(0);
  await expect(secretButton).not.toHaveAttribute("aria-current");
  await expect(secretButton).toBeFocused();

  await secretButton.press("Enter");
  await expect(page.locator("textarea.secret-value")).toHaveValue(fixture.secret_value);
});

test("a pending share cannot restore a hidden secret", async ({ page }) => {
  let releaseShare!: () => void;
  const shareReleased = new Promise<void>((resolve) => { releaseShare = resolve; });
  await page.route("**/shares", async (route) => {
    if (route.request().method() !== "POST") {
      await route.continue();
      return;
    }
    await shareReleased;
    await route.fulfill({
      status: 200,
      contentType: "application/json",
      body: JSON.stringify({ token: "delayed-e2e-token" }),
    });
  });

  await loginAndUnlock(page);
  await page
    .getByRole("button", { name: new RegExp(fixture.project_name) })
    .first()
    .click();
  await page
    .getByRole("heading", { name: "Environments" })
    .locator("xpath=following-sibling::ul[1]")
    .getByRole("button")
    .first()
    .click();
  await page.getByRole("button", { name: fixture.secret_name }).click();
  await page.getByRole("button", { name: "Create one-time share link" }).click();
  await page.getByRole("button", { name: "Hide secret" }).click();
  releaseShare();

  await expect(page.locator("textarea.secret-value")).toHaveCount(0);
  await expect(page.locator("textarea.share-link")).toHaveCount(0);
});
