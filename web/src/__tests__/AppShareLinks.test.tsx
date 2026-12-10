import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { App } from "../App";
import * as api from "../api";
import * as wasm from "../wasm";

vi.mock("../Landing", () => ({ Landing: () => <div>landing</div> }));
vi.mock("../VaultApp", () => ({ VaultApp: () => <div>vault</div> }));
vi.mock("../AccountApp", () => ({ AccountApp: () => <div>account</div> }));
vi.mock("../AuthCallback", () => ({ AuthCallback: () => <div>callback</div> }));
vi.mock("../seo/SeoPage", () => ({ SeoPage: () => <div>guide</div> }));
vi.mock("../api", () => ({
  fetchShare: vi.fn(),
  ShareUnavailable: class ShareUnavailable extends Error {},
}));
vi.mock("../wasm", () => ({
  loadWasm: vi.fn(),
  share_open: vi.fn(),
  share_passphrase_key: vi.fn(),
}));

const token = "00112233445566778899aabbccddeeff";
const fragment = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const originalUrl = window.location.href;

afterEach(() => {
  cleanup();
  window.history.replaceState(null, "", originalUrl);
});

describe("App share links with and without a trailing slash", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.fetchShare).mockResolvedValue({
      encBlob: new Uint8Array([2]),
      passphraseSalt: null,
    });
    vi.mocked(wasm.loadWasm).mockResolvedValue(undefined);
    vi.mocked(wasm.share_open).mockReturnValue(new TextEncoder().encode("synthetic secret"));
  });

  it.each([`/s/${token}#${fragment}`, `/s/${token}/#${fragment}`])(
    "waits for an explicit reveal at %s, then fetches the same token",
    async (url) => {
      window.history.replaceState(null, "", url);

      render(<App />);
      await act(async () => {});

      expect(screen.queryByText("landing")).not.toBeInTheDocument();
      expect(screen.getByRole("heading", { name: "You’ve received a secret" })).toBeVisible();
      expect(window.location.hash).toBe(`#${fragment}`);
      expect(api.fetchShare).not.toHaveBeenCalled();

      fireEvent.click(screen.getByRole("button", { name: "Reveal secret" }));

      await waitFor(() => {
        expect(api.fetchShare).toHaveBeenCalledExactlyOnceWith(token);
      });
      expect(
        await screen.findByRole("textbox", { name: "Shared secret" }),
      ).toHaveValue("synthetic secret");
    },
  );
});
