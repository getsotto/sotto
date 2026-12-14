import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";

import { AccessConnectionPanel, AccessPilotEntry } from "../AccessConnectionPanel";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("lets the owner restart expired setup and continue through the new handoff", async () => {
  const issued = () => Response.json({
    connection: "disconnected",
    pending: { attempt_id: "new", kind: "enable", state: "issued" },
  });
  const fetch = vi.fn()
    .mockResolvedValueOnce(Response.json({
      connection: "disconnected",
      pending: { attempt_id: "old", kind: "enable", state: "expired" },
    }))
    .mockResolvedValueOnce(Response.json({ attempt_id: "new", handoff_url: "https://access.example/setup#code=new" }))
    .mockResolvedValueOnce(issued())
    .mockResolvedValueOnce(issued())
    .mockResolvedValueOnce(Response.json({ connection: "active", pending: null }));
  vi.stubGlobal("fetch", fetch);
  render(<AccessConnectionPanel orgId="org-a" deleting={false} />);

  fireEvent.click(await screen.findByRole("button", { name: "Restart setup" }));
  const link = await screen.findByRole("link", { name: "Continue in Access" });
  expect(link.getAttribute("href")).toBe("https://access.example/setup#code=new");
  expect(fetch).toHaveBeenNthCalledWith(2, "/integrations/access/v1/orgs/org-a/connection/enable",
    expect.objectContaining({ method: "POST" }));

  const refresh = screen.getByRole("button", { name: "Refresh status" });
  await act(async () => { fireEvent.click(refresh); });
  expect(screen.getByRole("link", { name: "Continue in Access" })).toBe(link);
  await act(async () => { fireEvent.click(refresh); });
  expect(screen.queryByRole("link", { name: "Continue in Access" })).toBeNull();
});

it("allows an owner to disconnect while organisation deletion is pending", async () => {
  vi.stubGlobal("confirm", vi.fn(() => true));
  const fetch = vi.fn()
    .mockResolvedValueOnce(Response.json({ connection: "active", pending: null }))
    .mockResolvedValueOnce(new Response(null, { status: 204 }))
    .mockResolvedValueOnce(Response.json({ connection: "disconnected", pending: null }));
  vi.stubGlobal("fetch", fetch);
  render(<AccessConnectionPanel orgId="org-a" deleting />);

  fireEvent.click(await screen.findByRole("button", { name: "Disconnect Access" }));
  expect(await screen.findByText("Disconnected")).toBeDefined();
  expect(fetch).toHaveBeenNthCalledWith(2, "/integrations/access/v1/orgs/org-a/connection",
    expect.objectContaining({ method: "DELETE" }));
});

it("keeps setup hidden when the integration is unconfigured", async () => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null, { status: 404 })));
  await act(async () => { render(<AccessConnectionPanel orgId="org-a" deleting={false} />); });
  expect(screen.queryByRole("heading", { name: "Sotto Access" })).toBeNull();
});


it("keeps owner revocation available when pilot admission is suspended", async () => {
  const fetch = vi.fn().mockResolvedValue(Response.json({ connection: "active", pending: null, pilot_admitted: false }));
  vi.stubGlobal("fetch", fetch);
  render(<AccessConnectionPanel orgId="org-a" deleting={false} />);

  expect(await screen.findByRole("button", { name: "Disconnect Access" })).toBeDefined();
  expect(screen.queryByRole("button", { name: "Rotate credential" })).toBeNull();
  expect(screen.queryByRole("link", { name: "Open Sotto Access" })).toBeNull();
});

it("shows only the authorised organisation destination to a member", async () => {
  const fetch = vi.fn()
    .mockResolvedValueOnce(Response.json({ launch_url: "https://access.example/orgs/org-a/connection" }))
    .mockResolvedValueOnce(new Response(null, { status: 404 }));
  vi.stubGlobal("fetch", fetch);
  const view = render(<AccessPilotEntry key="org-a" orgId="org-a" />);
  expect((await screen.findByRole("link", { name: "Open Sotto Access" })).getAttribute("href"))
    .toBe("https://access.example/orgs/org-a/connection");
  expect(fetch).toHaveBeenNthCalledWith(1, "/integrations/access/v1/orgs/org-a/entry",
    expect.objectContaining({ credentials: "include" }));
  await act(async () => { view.rerender(<AccessPilotEntry key="org-b" orgId="org-b" />); });
  expect(screen.queryByRole("link", { name: "Open Sotto Access" })).toBeNull();
});
