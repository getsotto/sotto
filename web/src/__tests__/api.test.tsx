import { afterEach, describe, expect, it, vi } from "vitest";

import {
  createShare,
  fetchAccessConnection,
  fetchAgentPolicy,
  fetchEnvironmentProject,
  fetchGrantDeadlines,
  fetchPayerTransfers,
  me,
  postRotate,
  putGrantDeadline,
  quotePayerTransfer,
  ServerUnreachableError,
  updateAgentPolicy,
} from "../api";

afterEach(() => vi.unstubAllGlobals());

it("keeps Access on its independently versioned URL", async () => {
  const fetch = vi.fn().mockResolvedValue(new Response(null, { status: 404 }));
  vi.stubGlobal("fetch", fetch);
  await expect(fetchAccessConnection("org")).resolves.toBeNull();
  const [path, init] = fetch.mock.calls[0];
  expect(path).toBe("/integrations/access/v1/orgs/org/connection");
  expect(new Headers(init.headers).has("Sotto-API-Version")).toBe(false);
});

describe("share creation responses", () => {
  it("preserves a known quota explanation without retrying", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response("free accounts may have only 3 active share links", {
      status: 402,
      headers: { "x-sotto-error-code": "quota" },
    }));
    vi.stubGlobal("fetch", fetch);

    await expect(createShare(new Uint8Array([1]), 1)).rejects.toThrow(
      "Could not create the share link: free accounts may have only 3 active share links",
    );
    expect(fetch).toHaveBeenCalledOnce();
  });

  it.each(["", "   "])("retains the status fallback for an empty quota body %j", async (body) => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(body, {
      status: 402,
      headers: { "x-sotto-error-code": "quota" },
    })));
    await expect(createShare(new Uint8Array([1]), 1)).rejects.toThrow("server error (402)");
  });

  it("retains the status fallback for an unrecognised response", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response("untrusted explanation", {
      status: 500,
      headers: { "x-sotto-error-code": "unknown" },
    })));
    await expect(createShare(new Uint8Array([1]), 1)).rejects.toThrow("server error (500)");
  });

  it.each(["network", "abort"] as const)("preserves a quota body-read %s failure", async (kind) => {
    const cause = kind === "abort"
      ? Object.assign(new Error("cancelled"), { name: "AbortError" })
      : new TypeError("connection closed");
    const response = new Response(null, { status: 402, headers: { "x-sotto-error-code": "quota" } });
    vi.spyOn(response, "text").mockRejectedValue(cause);
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(response));
    const error: unknown = await createShare(new Uint8Array([1]), 1).catch((caught: unknown) => caught);
    if (kind === "abort") {
      expect(error).toBe(cause);
    } else {
      expect(error).toBeInstanceOf(ServerUnreachableError);
      expect((error as ServerUnreachableError).cause).toBe(cause);
    }
  });

  it("returns a successful token", async () => {
    const fetch = vi.fn().mockResolvedValue(Response.json({ token: "synthetic-token" }));
    vi.stubGlobal("fetch", fetch);
    await expect(createShare(new Uint8Array([1]), 1)).resolves.toBe("synthetic-token");
    const headers = new Headers(fetch.mock.calls[0][1].headers);
    expect(headers.get("Sotto-API-Version")).toBe("1");
    expect(headers.get("content-type")).toBe("application/json");
  });
});

describe("payer transfer listing", () => {
  it("passes the continuation cursor and returns the next page cursor", async () => {
    const fetch = vi.fn().mockResolvedValue(Response.json({ transfers: [], next_cursor: "transfer:older" }));
    vi.stubGlobal("fetch", fetch);

    await expect(fetchPayerTransfers("transfer:newer")).resolves.toEqual({
      transfers: [],
      nextCursor: "transfer:older",
    });
    expect(fetch).toHaveBeenCalledWith(
      "/billing/transfers?limit=50&before=transfer%3Anewer",
      expect.objectContaining({ credentials: "include" }),
    );
  });
});

describe("payer quote timing", () => {
  afterEach(() => vi.restoreAllMocks());

  const input = { beneficiaryId: "member", counterpartyUserId: "admin", destinationKind: "sponsor" as const };

  it.each([0, 500, 12_000])("includes the whole request delay of %i ms in quote expiry", async (delay) => {
    let now = 100;
    vi.spyOn(performance, "now").mockImplementation(() => now);
    vi.spyOn(Date, "now").mockImplementation(() => 500_000 + now - 100);
    vi.stubGlobal("fetch", vi.fn().mockImplementation(async () => {
      now += delay;
      return Response.json({ quote_expires_at_epoch: 1010, server_now_epoch: 1000 });
    }));

    const quote = await quotePayerTransfer(input);
    expect(quote).toHaveProperty("quoteExpiresAtMonotonic", 9_100);
    expect(quote).toHaveProperty("quoteExpiresAtWallClock", 509_000);
    expect(quote.quoteExpiresAtEpoch).toBe(1010);
  });

  it("keeps older servers without a timestamp working", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json({ quote_expires_at_epoch: 1010 })));
    const quote = await quotePayerTransfer(input);
    expect(quote).not.toHaveProperty("quoteExpiresAtMonotonic");
    expect(quote).not.toHaveProperty("quoteExpiresAtWallClock");
    expect(quote.quoteExpiresAtEpoch).toBe(1010);
  });

  it.each([null, "invalid"])("does not trust an invalid server timestamp %j", async (serverNow) => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json({
      quote_expires_at_epoch: 1010, server_now_epoch: serverNow,
    })));
    const quote = await quotePayerTransfer(input);
    expect(quote).toHaveProperty("quoteExpiresAtMonotonic", NaN);
    expect(quote).toHaveProperty("quoteExpiresAtWallClock", NaN);
  });
});

describe("environment project lookup", () => {
  it("reports a temporary failure with the status so the vault can offer a retry", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response(null, { status: 503 }));
    vi.stubGlobal("fetch", fetch);

    await expect(fetchEnvironmentProject("o1", "e1")).rejects.toThrow(
      "Could not open the environment (503).",
    );
    expect(fetch).toHaveBeenCalledWith(
      "/orgs/o1/environments/e1/project",
      expect.objectContaining({ credentials: "include" }),
    );
  });

  it("returns the project id from a successful lookup", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json("proj-1")));
    await expect(fetchEnvironmentProject("o1", "e1")).resolves.toBe("proj-1");
  });
});

describe("me response errors", () => {
  it.each([
    ["fetch", (cause: TypeError) => Promise.reject(cause)],
    ["json", (cause: TypeError) => {
      const response = Response.json({ user_id: "alice" });
      vi.spyOn(response, "json").mockRejectedValue(cause);
      return Promise.resolve(response);
    }],
  ])("reports a failed %s as an unreachable server with the original cause", async (_stage, result) => {
    const cause = new TypeError("connection closed");
    vi.stubGlobal("fetch", vi.fn().mockImplementation(() => result(cause)));

    const error: unknown = await me().catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(ServerUnreachableError);
    expect((error as Error).message).toBe(
      "Could not reach the server. This is a connection problem and says nothing about your " +
        "data: Sotto encrypts secrets before they leave your device, so nothing readable is " +
        "stored anywhere else.",
    );
    expect((error as ServerUnreachableError).cause).toBe(cause);
  });

  it.each([
    ["fetch", (abort: Error) => Promise.reject(abort)],
    ["json", (abort: Error) => {
      const response = Response.json({ user_id: "alice" });
      vi.spyOn(response, "json").mockRejectedValue(abort);
      return Promise.resolve(response);
    }],
  ])("preserves an AbortError from %s", async (_stage, result) => {
    const abort = Object.assign(new Error("cancelled"), { name: "AbortError" });
    vi.stubGlobal("fetch", vi.fn().mockImplementation(() => result(abort)));

    await expect(me()).rejects.toBe(abort);
  });

  it("reports malformed JSON without calling the server unreachable", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response("invalid json")));

    const error: unknown = await me().catch((caught: unknown) => caught);

    expect(error).toBeInstanceOf(Error);
    expect(error).not.toBeInstanceOf(ServerUnreachableError);
    expect((error as Error).message).toBe("The server sent a response this app could not read.");
  });

  it("reports an HTTP 503 as a status error", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(null, { status: 503 })));

    await expect(me()).rejects.toMatchObject({ name: "Error", message: "server error (503)" });
  });

  it("returns the user from a readable response", async () => {
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(Response.json({ user_id: "alice" })));

    await expect(me()).resolves.toEqual({ userId: "alice" });
  });
});

describe("assisted removal requests", () => {
  const grant = {
    user_id: "member/a", grant_generation: 20, deadline_revision: null,
    deadline_at: null, status: "permanent",
  };

  it("uses the legacy flow when the server does not advertise assisted removal", async () => {
    const fetch = vi.fn().mockResolvedValue(Response.json({ capabilities: [] }));
    vi.stubGlobal("fetch", fetch);

    await expect(fetchGrantDeadlines("env/a")).resolves.toBeNull();
    expect(fetch).toHaveBeenCalledExactlyOnceWith("/server/info", {
      credentials: "include", headers: new Headers({ "Sotto-API-Version": "1" }),
    });
  });

  it("keeps the generation and explicit null revision on a first write", async () => {
    const fetch = vi.fn()
      .mockResolvedValueOnce(Response.json({ capabilities: ["assisted-removal-v1"] }))
      .mockResolvedValueOnce(Response.json({ items: [grant] }))
      .mockResolvedValueOnce(Response.json({
        ...grant, deadline_revision: 0, deadline_at: "2099-12-01T10:00:00Z", status: "scheduled",
      }));
    vi.stubGlobal("fetch", fetch);

    const rows = await fetchGrantDeadlines("env/a");
    expect(fetch).toHaveBeenNthCalledWith(2, "/environments/env%2Fa/grant-deadlines", {
      credentials: "include", cache: "no-store", headers: new Headers({ "Sotto-API-Version": "1" }),
    });
    expect(rows).toEqual([{
      userId: "member/a", grantGeneration: 20, deadlineRevision: null, deadlineAt: null, status: "permanent",
    }]);
    await expect(putGrantDeadline("env/a", rows?.[0] ?? expect.unreachable("Expected an advertised grant."), "2099-12-01T10:00:00Z")).resolves.toMatchObject({
      deadlineRevision: 0, status: "scheduled",
    });
    expect(fetch).toHaveBeenNthCalledWith(3, "/environments/env%2Fa/grant-deadlines/member%2Fa",
      expect.objectContaining({
        credentials: "include",
        method: "PUT",
        body: JSON.stringify({
          grant_generation: 20, deadline_revision: null, deadline_at: "2099-12-01T10:00:00Z",
        }),
      }),
    );
  });

  it("only sends rotation deadline revisions when supplied", async () => {
    const fetch = vi.fn().mockResolvedValue(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    const rotation = { baseRevision: 7, grants: [], dataKeys: [], machineGrants: [], historyKeys: [] };

    await postRotate("env/a", rotation);
    await postRotate("env/a", {
      ...rotation, deadlineRevisions: [{ userId: "member/a", grantGeneration: 20, deadlineRevision: 0 }],
    });
    expect(JSON.parse(fetch.mock.calls[0][1].body)).not.toHaveProperty("deadline_revisions");
    expect(JSON.parse(fetch.mock.calls[1][1].body).deadline_revisions).toEqual([
      { user_id: "member/a", grant_generation: 20, deadline_revision: 0 },
    ]);
  });
});

describe("agent policy responses", () => {
  it.each([null, {}, { delegations_enabled: "false", revision: 0 },
    { delegations_enabled: true, revision: -1 }, { delegations_enabled: true, revision: 0.5 },
    { delegations_enabled: true, revision: "0" },
    { delegations_enabled: true, revision: Number.MAX_SAFE_INTEGER + 1 },
  ])("rejects malformed GET and PUT responses %j", async (body) => {
    vi.stubGlobal("fetch", vi.fn().mockImplementation(async () => Response.json(body)));
    await expect(fetchAgentPolicy("org")).rejects.toThrow("invalid agent policy");
    await expect(updateAgentPolicy("org", { delegationsEnabled: false, revision: 0 }))
      .rejects.toThrow("invalid agent policy");
  });

  it("preserves false and revision zero and recognises a stale write", async () => {
    const fetch = vi.fn()
      .mockResolvedValueOnce(Response.json({ delegations_enabled: false, revision: 0 }))
      .mockResolvedValueOnce(new Response(null, { status: 409 }));
    vi.stubGlobal("fetch", fetch);

    await expect(fetchAgentPolicy("org/a")).resolves.toEqual({ delegationsEnabled: false, revision: 0 });
    await expect(updateAgentPolicy("org/a", { delegationsEnabled: true, revision: 0 })).resolves.toBeNull();
    expect(fetch.mock.calls[1][0]).toMatch(/\/orgs\/org%2Fa\/agent-policy$/);
    expect(fetch.mock.calls[1][1].method).toBe("PUT");
    expect(JSON.parse(fetch.mock.calls[1][1].body)).toEqual({ delegations_enabled: true, revision: 0 });
  });
});
