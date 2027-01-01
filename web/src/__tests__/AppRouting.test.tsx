import { readFileSync } from "node:fs";
import { resolve } from "node:path";

import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { App } from "../App";

vi.mock("../Landing", () => ({ Landing: () => <div>landing</div> }));
vi.mock("../VaultApp", () => ({
  VaultApp: ({ destination }: { destination?: unknown }) => (
    <div data-destination={destination === undefined ? undefined : JSON.stringify(destination)}>vault</div>
  ),
}));
vi.mock("../AccountApp", () => ({ AccountApp: () => <div>account</div> }));
vi.mock("../AuthCallback", () => ({ AuthCallback: () => <div>callback</div> }));
vi.mock("../seo/SeoPage", () => ({ SeoPage: () => <div>guide</div> }));
vi.mock("../RecipientPage", () => ({
  RecipientPage: ({ token }: { token: string }) => <div>recipient:{token}</div>,
}));

// Vitest globals are off, so Testing Library's automatic cleanup never registers: without this the
// DOM of one test leaks into the next and role queries match more than one element.
const originalTitle = document.title;
afterEach(() => {
  cleanup();
  document.title = originalTitle;
  visit("/");
});

function visit(path: string) {
  window.history.replaceState(null, "", path);
}

describe("App launch routing", () => {
  it("keeps the landing page at the root", () => {
    visit("/");

    render(<App />);

    expect(screen.getByText("landing")).toBeInTheDocument();
  });

  it("preserves the installed app identity and launches into the vault", () => {
    const manifest = JSON.parse(
      readFileSync(resolve(import.meta.dirname, "../../public/site.webmanifest"), "utf8"),
    );
    expect(manifest.id).toBe("/");
    expect(manifest.start_url).toBe("/app");
    visit(manifest.start_url);

    render(<App />);

    expect(screen.getByText("vault")).toBeInTheDocument();
  });
});

describe("App document titles", () => {
  const landingTitle = "Sotto: end-to-end encrypted secret sync";
  beforeEach(() => {
    document.title = landingTitle;
  });

  it.each([
    ["/app", "Vault | Sotto"],
    ["/app/", "Vault | Sotto"],
    ["/cloud", "Cloud account | Sotto"],
    ["/cloud/", "Cloud account | Sotto"],
    ["/s/example-token", "Shared secret | Sotto"],
    ["/s/example-token#synthetic", "Shared secret | Sotto"],
    ["/s/%FF", "Invalid share link | Sotto"],
  ])("sets a static title for %s", (path, title) => {
    visit(path);
    const { unmount } = render(<StrictMode><App /></StrictMode>);

    expect(document.title).toBe(title);
    // Titles must stay static: never the token, fragment or any secret content.
    expect(document.title).not.toMatch(/example-token|synthetic|%FF/i);
    unmount();
    expect(document.title).toBe(landingTitle);
  });

  it("updates the title when switching application surfaces and restores the landing title", () => {
    visit("/cloud");
    const { rerender } = render(<App />);
    expect(document.title).toBe("Cloud account | Sotto");

    visit("/app");
    rerender(<App />);
    expect(document.title).toBe("Vault | Sotto");

    visit("/s/example-token");
    rerender(<App />);
    expect(document.title).toBe("Shared secret | Sotto");

    visit("/s/%FF");
    rerender(<App />);
    expect(document.title).toBe("Invalid share link | Sotto");

    visit("/");
    rerender(<App />);
    expect(document.title).toBe(landingTitle);
  });

  it.each(["/", "/share-env-files"])("leaves the existing title alone on %s", (path) => {
    visit(path);
    const title = path === "/" ? landingTitle : "A prerendered guide | Sotto";
    document.title = title;
    render(<App />);
    expect(screen.getByText(path === "/" ? "landing" : "guide")).toBeInTheDocument();
    expect(document.title).toBe(title);
  });
});

describe("App vault destination routing", () => {
  it.each([
    ["/app/orgs/demo/members", { kind: "members", orgId: "demo" }],
    ["/app/orgs/demo/members/", { kind: "members", orgId: "demo" }],
    ["/app/orgs/demo/environments/staging", { kind: "environment", orgId: "demo", envId: "staging" }],
    ["/app/orgs/demo/environments/staging/", { kind: "environment", orgId: "demo", envId: "staging" }],
  ])("routes %s to the vault with its destination", (path, destination) => {
    visit(path);

    render(<App />);

    expect(screen.getByText("vault")).toHaveAttribute("data-destination", JSON.stringify(destination));
    expect(screen.queryByText("landing")).not.toBeInTheDocument();
  });

  it.each([
    "/app/orgs/demo/members//",
    "/app/orgs/demo/members/extra",
    "/app/orgs/demo/environments/staging//",
    "/app/orgs/demo/environments/staging/extra",
    "/app/orgs/demo/environments/",
  ])("keeps %s on the landing fallback", (path) => {
    visit(path);

    render(<App />);

    expect(screen.getByText("landing")).toBeInTheDocument();
    expect(screen.queryByText("vault")).not.toBeInTheDocument();
  });
});

describe("App share-link routing", () => {
  it("routes the account surface separately from the vault", () => {
    visit("/cloud");

    render(<App />);

    expect(screen.getByText("account")).toBeInTheDocument();
    expect(screen.queryByText("vault")).not.toBeInTheDocument();
  });

  it.each(["/s/%", "/s/%FF", "/s/%/", "/s/%FF/"])("renders an invalid link for the malformed share path %s", (path) => {
    visit(path);

    expect(() => render(<App />)).not.toThrow();

    expect(screen.getByRole("heading")).toHaveTextContent("This link is invalid");
    expect(screen.getByRole("alert")).toHaveTextContent("malformed");
    // A malformed token must not reach the recipient page (and its share fetch).
    expect(screen.queryByText(/^recipient:/)).not.toBeInTheDocument();
  });

  it("routes an ordinary token to the recipient page unchanged", () => {
    visit("/s/example-token");

    render(<App />);

    expect(screen.getByText("recipient:example-token")).toBeInTheDocument();
  });

  it("decodes a valid percent-encoded token before routing", () => {
    visit("/s/hello%20world");

    render(<App />);

    expect(screen.getByText("recipient:hello world")).toBeInTheDocument();
  });

  it.each(["/s/example-token", "/s/example-token/"])(
    "routes %s to the recipient page with the same token and preserves the fragment",
    (path) => {
      visit(`${path}#synthetic`);

      render(<App />);

      expect(screen.getByText("recipient:example-token")).toBeInTheDocument();
      expect(window.location.hash).toBe("#synthetic");
    },
  );

  it("decodes a percent-encoded token before a trailing slash", () => {
    visit("/s/hello%20world/");

    render(<App />);

    expect(screen.getByText("recipient:hello world")).toBeInTheDocument();
  });

  it.each(["/s/example-token//", "/s/example-token/extra", "/s/example-token/extra/", "/s/", "/s//"])(
    "keeps %s outside the recipient route",
    (path) => {
      visit(path);

      render(<App />);

      expect(screen.getByText("landing")).toBeInTheDocument();
      expect(screen.queryByText(/^recipient:/)).not.toBeInTheDocument();
    },
  );
});
