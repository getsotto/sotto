import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { Landing } from "../Landing";

const INSTALL_CMD =
  "curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh";
const POWERSHELL_INSTALL_CMD =
  "irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

// Only the network boundary is stubbed: the real `Landing` renders and calls the real
// `fetchCommunity`, so these tests exercise the same code path a visitor hits.
async function renderLanding(fetchStub: ReturnType<typeof vi.fn>) {
  vi.stubGlobal("fetch", fetchStub);
  const view = render(<Landing />);
  // Let the rejected/resolved fetch and the `.then(setStats)` that follows it settle.
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  return view;
}

function expectLandingStillUsable() {
  expect(screen.getByRole("link", { name: "Star on GitHub" })).toBeInTheDocument();
  expect(screen.getByRole("link", { name: "Good first issues" })).toBeInTheDocument();
  expect(screen.getByRole("link", { name: "Contributing" })).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: "Copy macOS/Linux install command" }),
  ).toBeInTheDocument();
  expect(
    screen.getByRole("button", { name: "Copy Windows PowerShell install command" }),
  ).toBeInTheDocument();
}

function expectNoStatsAndNoFallbackNoise(container: HTMLElement) {
  expect(container.querySelector(".community-stats")).toBeNull();
  expect(screen.queryByText(/\b0 (stars?|forks?|contributors?)\b/)).not.toBeInTheDocument();
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  expect(screen.queryByRole("link", { name: "View all contributors on GitHub" })).not.toBeInTheDocument();
}

describe("Landing community statistics", () => {
  it("shows the statistics for a valid snapshot", async () => {
    const fetchStub = vi.fn().mockResolvedValue(
      new Response(
        JSON.stringify({
          stars: 12,
          forks: 3,
          repo_url: "https://github.com/getsotto/sotto",
          contributor_count: 4,
          contributors: [
            { login: "alice", html_url: "https://github.com/alice", contributions: 5 },
            { login: "bob", html_url: "https://github.com/bob", contributions: 2 },
          ],
        }),
        { status: 200, headers: { "Content-Type": "application/json" } },
      ),
    );

    const { container } = await renderLanding(fetchStub);

    expect(fetchStub).toHaveBeenCalledTimes(1);
    expect(container.querySelector(".community-stats")).toHaveTextContent(
      "12 stars · 3 forks · 4 contributors",
    );
    expect(screen.getByRole("link", { name: "View all contributors on GitHub" })).toHaveAttribute(
      "href", "https://github.com/getsotto/sotto/graphs/contributors",
    );
    expect(screen.getByRole("link", { name: "alice" })).toHaveAttribute(
      "href", "https://github.com/alice",
    );
    expectLandingStillUsable();
  });

  it("does not add a directory link when the preview lists everyone", async () => {
    const fetchStub = vi.fn().mockResolvedValue(
      Response.json({
        stars: 0,
        forks: 0,
        repo_url: "https://github.com/getsotto/sotto",
        contributor_count: 2,
        contributors: [
          { login: "alice", html_url: "https://github.com/alice", contributions: 5 },
          { login: "bob", html_url: "https://github.com/bob", contributions: 2 },
        ],
      }),
    );

    await renderLanding(fetchStub);

    expect(screen.getByRole("link", { name: "bob" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "View all contributors on GitHub" })).not.toBeInTheDocument();
  });

  it("omits the statistics when the request is rejected", async () => {
    const fetchStub = vi.fn().mockRejectedValue(new TypeError("Failed to fetch"));

    const { container } = await renderLanding(fetchStub);

    expect(fetchStub).toHaveBeenCalledTimes(1);
    expectNoStatsAndNoFallbackNoise(container);
    expectLandingStillUsable();
  });

  it("omits the statistics on an HTTP 503", async () => {
    const fetchStub = vi.fn().mockResolvedValue(new Response(null, { status: 503 }));

    const { container } = await renderLanding(fetchStub);

    expect(fetchStub).toHaveBeenCalledTimes(1);
    expectNoStatsAndNoFallbackNoise(container);
    expectLandingStillUsable();
  });

  it("omits the statistics when the response body is not valid JSON", async () => {
    const fetchStub = vi.fn().mockResolvedValue(
      new Response("not JSON", { status: 200, headers: { "Content-Type": "application/json" } }),
    );

    const { container } = await renderLanding(fetchStub);

    expect(fetchStub).toHaveBeenCalledTimes(1);
    expectNoStatsAndNoFallbackNoise(container);
    expectLandingStillUsable();
  });
});

describe("Landing install copy buttons", () => {
  it("copies each install command from a distinctly named button", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    const fetchStub = vi.fn().mockRejectedValue(new TypeError("Failed to fetch"));

    await renderLanding(fetchStub);

    const unix = screen.getByRole("button", { name: "Copy macOS/Linux install command" });
    const windows = screen.getByRole("button", {
      name: "Copy Windows PowerShell install command",
    });

    fireEvent.click(unix);
    expect(await screen.findByRole("button", { name: "Copied macOS/Linux install command" })).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledExactlyOnceWith(INSTALL_CMD);

    fireEvent.click(windows);
    expect(
      await screen.findByRole("button", { name: "Copied Windows PowerShell install command" }),
    ).toBeInTheDocument();
    expect(writeText).toHaveBeenNthCalledWith(2, POWERSHELL_INSTALL_CMD);
    expect(writeText).toHaveBeenCalledTimes(2);
  });

  it("explains how to copy manually when a clipboard write rejects", async () => {
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText: vi.fn().mockRejectedValue(new Error("permission denied")) },
    });
    const fetchStub = vi.fn().mockRejectedValue(new TypeError("Failed to fetch"));

    await renderLanding(fetchStub);
    fireEvent.click(screen.getByRole("button", { name: "Copy macOS/Linux install command" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Copy failed. Select the command above and copy it manually.",
    );
  });

  it("explains how to copy manually when the clipboard API is unavailable", async () => {
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: undefined,
    });
    const fetchStub = vi.fn().mockRejectedValue(new TypeError("Failed to fetch"));

    await renderLanding(fetchStub);
    fireEvent.click(screen.getByRole("button", { name: "Copy Windows PowerShell install command" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Copy failed. Select the command above and copy it manually.",
    );
  });

  it("prevents overlapping writes and clears failure feedback after a successful retry", async () => {
    let rejectWrite!: (reason: Error) => void;
    const firstWrite = new Promise<void>((_, reject) => { rejectWrite = reject; });
    const writeText = vi.fn()
      .mockReturnValueOnce(firstWrite)
      .mockResolvedValueOnce(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    await renderLanding(vi.fn().mockRejectedValue(new TypeError("Failed to fetch")));

    const button = screen.getByRole("button", { name: "Copy macOS/Linux install command" });
    fireEvent.click(button);
    expect(button).toBeDisabled();
    fireEvent.click(button);
    expect(writeText).toHaveBeenCalledTimes(1);
    await act(async () => { rejectWrite(new Error("permission denied")); });
    expect(await screen.findByRole("alert")).toHaveTextContent("Copy failed.");
    expect(button).toBeEnabled();

    fireEvent.click(button);
    expect(await screen.findByRole("button", { name: "Copied macOS/Linux install command" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(writeText).toHaveBeenCalledTimes(2);
  });
});
