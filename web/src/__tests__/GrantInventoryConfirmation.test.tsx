import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { GrantInventoryConfirmation } from "../GrantInventoryConfirmation";
import { loginDestination, vaultDestination } from "../vaultDestination";

const campaignId = "decafbad-1234-4321-9abc-123456789abc";
const path = `/app/orgs/org-a/environments/env-a/grant-inventory/${campaignId}`;

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("preserves the scoped campaign path across login and rejects extra URL data", () => {
  expect(vaultDestination(path)).toEqual({ kind: "environment", orgId: "org-a", envId: "env-a", campaignId });
  expect(loginDestination(path)).toBe(path);
  expect(loginDestination(`${path}?token=secret`)).toBe("/app");
  expect(loginDestination(`${path}#secret`)).toBe("/app");
  expect(vaultDestination(path.replace(campaignId, "invalid"))).toBeNull();
});

it("issues only after confirmation and copies only after a separate click", async () => {
  const token = "A".repeat(43);
  const fetch = vi.fn().mockResolvedValue(new Response(JSON.stringify({ token })));
  vi.stubGlobal("fetch", fetch);
  const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();

  render(<GrantInventoryConfirmation orgId="org-a" envId="env-a" campaignId={campaignId} />);
  expect(screen.getByText(campaignId)).toBeTruthy();
  expect(fetch).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Authorise this campaign" }));

  const copy = await screen.findByRole("button", { name: "Copy inventory token" });
  expect(fetch).toHaveBeenCalledWith(
    "/integrations/access/v1/orgs/org-a/environments/env-a/grant-inventory",
    expect.objectContaining({ credentials: "include", method: "POST", body: JSON.stringify({ campaign_id: campaignId }) }),
  );
  expect(screen.queryByText(token)).toBeNull();
  expect(writeText).not.toHaveBeenCalled();
  fireEvent.click(copy);
  await waitFor(() => expect(writeText).toHaveBeenCalledWith(token));
  act(() => window.dispatchEvent(new Event("pagehide")));
  expect(screen.queryByRole("button", { name: "Copy inventory token" })).toBeNull();
});

it("does not offer a token when the owner request is refused", async () => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null, { status: 403 })));
  render(<GrantInventoryConfirmation orgId="org-a" envId="env-a" campaignId={campaignId} />);
  fireEvent.click(screen.getByRole("button", { name: "Authorise this campaign" }));

  expect((await screen.findByRole("alert")).textContent).toContain("eligible organisation owner");
  expect(screen.queryByRole("button", { name: "Copy inventory token" })).toBeNull();
});
