import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import * as api from "../api";
import type { Environment, Project } from "../api";
import { bytesToUrlSafeB64 } from "../base64";
import { VaultView } from "../VaultView";
import * as vault from "../vault";
import type { SecretEntry } from "../vault";

vi.mock("../TeamPanel", () => ({ TeamPanel: () => null }));

vi.mock("../api", () => ({
  createGrant: vi.fn(),
  createShare: vi.fn(),
  fetchEnvironments: vi.fn(),
  fetchEnvironmentProject: vi.fn(),
  fetchGrantDeadlines: vi.fn(async () => null),
  fetchGrantHolders: vi.fn(),
  fetchHistory: vi.fn(),
  fetchMachineTokens: vi.fn(),
  fetchMembers: vi.fn(),
  fetchMyGrant: vi.fn(),
  fetchAgentPolicy: async () => ({ delegationsEnabled: true, revision: 0 }),
  fetchOrgs: vi.fn(),
  fetchProjects: vi.fn(),
  fetchSecrets: vi.fn(),
  fetchSnapshot: vi.fn(),
  grantOrgKey: vi.fn(),
  postRotate: vi.fn(),
  putGrantDeadline: vi.fn(),
}));

vi.mock("../vault", () => ({
  decryptEnvName: vi.fn(),
  decryptOrgName: vi.fn(),
  decryptProjectName: vi.fn(),
  decryptSecretName: vi.fn(),
  decryptSecretValue: vi.fn(),
  openEnvGrant: vi.fn(),
  openOrgKey: vi.fn(),
  rewrapDataKey: vi.fn(),
  sealForShare: vi.fn(),
  sealGrantTo: vi.fn(),
}));

afterEach(cleanup);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function project(id: string): Project {
  return { id, encName: new Uint8Array([1]), orgId: null };
}

function environment(id: string): Environment {
  return { id, encName: new Uint8Array([2]), encVaultKey: null };
}

function secret(id: string, deleted = false): SecretEntry {
  return {
    id,
    encName: new Uint8Array([3]),
    encValue: new Uint8Array([4]),
    encDataKey: new Uint8Array([5]),
    version: 1,
    deleted,
  };
}

function renderVault() {
  render(
    <VaultView
      userId="owner"
      master={new Uint8Array(32)}
      encPrivateKeys={new Uint8Array([9])}
      onLogout={vi.fn()}
    />,
  );
}

describe("VaultView selection loading", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a"), project("project-b")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _envId, entry) => entry.id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
  });

  it("renders share-creation quota feedback as text without retrying", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("Alpha")]);
    vi.mocked(vault.decryptSecretValue).mockReturnValue("synthetic-value");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([1]), fragmentKey: new Uint8Array(32),
    });
    const explanation = "Could not create the share link: quota reached <b>3 active links</b>";
    vi.mocked(api.createShare).mockRejectedValue(new Error(explanation));
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "Alpha" }));
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe(explanation);
    expect(alert.querySelector("b")).toBeNull();
    expect(api.createShare).toHaveBeenCalledExactlyOnceWith(new Uint8Array([1]), 1);
    expect(screen.getByRole("textbox", { name: "Alpha" })).toHaveValue("synthetic-value");
  });

  it("filters loaded projects locally and opens a matching result", async () => {
    const ordinaryProjects = Array.from({ length: 40 }, (_value, index) => project(`project-${index}`));
    vi.mocked(api.fetchProjects).mockResolvedValue([
      ...ordinaryProjects,
      project("north-ledger"),
      project("south-ledger"),
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("ledger-env")]);

    renderVault();

    const filter = await screen.findByRole("searchbox", { name: "Filter projects by name" });
    fireEvent.change(filter, { target: { value: "LEDGER" } });

    const matches = screen.getAllByRole("button", { name: /ledger/ });
    expect(matches).toHaveLength(2);
    expect(matches[0]).toHaveTextContent("north-ledger");
    expect(matches[1]).toHaveTextContent("south-ledger");
    expect(screen.queryByRole("button", { name: /project-0/ })).not.toBeInTheDocument();
    expect(api.fetchProjects).toHaveBeenCalledTimes(1);

    fireEvent.click(matches[0]);
    expect(await screen.findByRole("button", { name: "ledger-env" })).toBeInTheDocument();
    expect(api.fetchEnvironments).toHaveBeenCalledWith("north-ledger");

    fireEvent.change(filter, { target: { value: "missing" } });
    expect(screen.getByText("No projects match this filter.")).toBeInTheDocument();

    fireEvent.change(filter, { target: { value: "" } });
    expect(screen.getByRole("button", { name: /project-0/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /north-ledger/ })).toBeInTheDocument();
    expect(api.fetchProjects).toHaveBeenCalledTimes(1);
  });

  it("filters loaded secret names locally and clears the query on environment switch", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(api.fetchSecrets).mockImplementation((envId) =>
      Promise.resolve(envId === "env-a" ? [secret("Alpha"), secret("Beta")] : [secret("Gamma")]),
    );

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    await screen.findByRole("button", { name: "Alpha" });

    const search = screen.getByRole("searchbox", { name: "Search secret names" });
    const resultStatus = screen.getByRole("status", { name: "Secret search results" });
    expect(resultStatus).toHaveTextContent("2 secret names available.");
    search.focus();
    fireEvent.change(search, { target: { value: "ALP" } });
    expect(screen.getByRole("button", { name: "Alpha" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Beta" })).toBeNull();
    expect(resultStatus).toHaveTextContent("1 secret name matches this search.");
    expect(search).toHaveFocus();
    expect(api.fetchSecrets).toHaveBeenCalledTimes(1);
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();

    fireEvent.change(search, { target: { value: "missing" } });
    expect(resultStatus).toHaveTextContent("No secret names match this search.");
    expect(search).toHaveFocus();

    fireEvent.change(search, { target: { value: "" } });
    expect(screen.getByRole("button", { name: "Alpha" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Beta" })).toBeInTheDocument();
    expect(resultStatus).toHaveTextContent("2 secret names available.");
    expect(search).toHaveFocus();
    expect(api.fetchSecrets).toHaveBeenCalledTimes(1);
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    await screen.findByRole("button", { name: "Gamma" });
    expect(screen.getByRole("searchbox", { name: "Search secret names" })).toHaveValue("");
  });

  it("clears a secret search with the Clear search action, including no-match and whitespace queries", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("Alpha"), secret("Beta")]);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    await screen.findByRole("button", { name: "Alpha" });

    const search = screen.getByRole("searchbox", { name: "Search secret names" });
    const resultStatus = screen.getByRole("status", { name: "Secret search results" });
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();

    fireEvent.change(search, { target: { value: "ALP" } });
    fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(search).toHaveValue("");
    expect(search).toHaveFocus();
    expect(screen.getByRole("button", { name: "Alpha" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Beta" })).toBeInTheDocument();
    expect(resultStatus).toHaveTextContent("2 secret names available.");
    expect(screen.queryByRole("button", { name: "Clear search" })).not.toBeInTheDocument();

    fireEvent.change(search, { target: { value: "missing" } });
    expect(resultStatus).toHaveTextContent("No secret names match this search.");
    fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(search).toHaveValue("");
    expect(search).toHaveFocus();
    expect(resultStatus).toHaveTextContent("2 secret names available.");
    expect(screen.getByRole("button", { name: "Beta" })).toBeInTheDocument();

    fireEvent.change(search, { target: { value: "   " } });
    expect(screen.getByRole("button", { name: "Clear search" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
    expect(search).toHaveValue("");
    expect(search).toHaveFocus();
    expect(resultStatus).toHaveTextContent("2 secret names available.");

    expect(api.fetchSecrets).toHaveBeenCalledTimes(1);
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();
  });

  it("shows the empty environment state without a search control", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-empty")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-empty" }));

    expect(await screen.findByText("No secrets in this environment.")).toBeInTheDocument();
    expect(screen.queryByRole("searchbox", { name: "Search secret names" })).not.toBeInTheDocument();
    expect(screen.queryByRole("status", { name: "Secret search results" })).not.toBeInTheDocument();
  });

  it("keeps personal projects usable when organisation discovery fails", async () => {
    vi.mocked(api.fetchOrgs).mockRejectedValue(new Error("organisations unavailable"));
    vi.mocked(api.fetchProjects).mockResolvedValue([project("personal-project")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("personal-env")]);

    renderVault();

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "organisations unavailable: organisations unavailable",
    );
    fireEvent.click(await screen.findByRole("button", { name: /personal-project/ }));
    expect(await screen.findByRole("button", { name: /personal-env/ })).toBeInTheDocument();
    expect(api.fetchEnvironments).toHaveBeenCalledWith("personal-project");
    expect(api.fetchProjects).toHaveBeenCalledTimes(1);
  });

  it("keeps organisation projects visible by fallback id when organisation discovery fails", async () => {
    vi.mocked(api.fetchOrgs).mockRejectedValue(new Error("organisations unavailable"));
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "org-project", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(vault.decryptProjectName).mockImplementation(() => {
      throw new Error("missing org key");
    });

    renderVault();

    expect(await screen.findByRole("button", { name: "org-project org-1" })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("organisations unavailable");
  });

  it("distinguishes projects with the same name by their owning organisation", async () => {
    const encName = new Uint8Array([1]);
    const encOrgKey = new Uint8Array([2]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "atlas", encName, role: "member", encOrgKey },
      { id: "beacon", encName, role: "member", encOrgKey },
      { id: "org-3", encName, role: "member", encOrgKey: null },
    ]);
    vi.mocked(vault.openOrgKey).mockReturnValue(new Uint8Array(32));
    vi.mocked(vault.decryptOrgName).mockReturnValueOnce("Atlas").mockReturnValueOnce("Beacon");
    vi.mocked(vault.decryptProjectName).mockReturnValue("api");
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "p-atlas", encName, orgId: "atlas" },
      { id: "p-beacon", encName, orgId: "beacon" },
      { id: "p-fallback", encName, orgId: "org-3" },
      { id: "p-personal", encName, orgId: null },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([]);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: "api Atlas" }));
    fireEvent.click(screen.getByRole("button", { name: "api Beacon" }));
    fireEvent.click(screen.getByRole("button", { name: "api org-3" }));
    expect(screen.getByRole("button", { name: "api personal" })).toBeInTheDocument();
    expect(vi.mocked(api.fetchEnvironments).mock.calls).toEqual([
      ["p-atlas"], ["p-beacon"], ["p-fallback"],
    ]);
    expect(await screen.findByText(/no environments/i)).toBeInTheDocument();
  });

  it("keeps environments from the latest project when requests resolve out of order", async () => {
    const first = deferred<Environment[]>();
    const second = deferred<Environment[]>();
    vi.mocked(api.fetchEnvironments).mockImplementation((projectId) => {
      if (projectId === "project-a") {
        return first.promise;
      }
      if (projectId === "project-b") {
        return second.promise;
      }
      return Promise.resolve([]);
    });

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(screen.getByRole("button", { name: /project-b/ }));

    await act(async () => {
      second.resolve([environment("env-b")]);
    });
    expect(await screen.findByRole("button", { name: "env-b" })).toBeInTheDocument();

    await act(async () => {
      first.resolve([environment("env-a")]);
    });
    expect(screen.getByRole("button", { name: "env-b" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "env-a" })).not.toBeInTheDocument();
  });

  it("keeps secrets from the latest environment when requests resolve out of order", async () => {
    const first = deferred<SecretEntry[]>();
    const second = deferred<SecretEntry[]>();
    vi.mocked(api.fetchEnvironments).mockResolvedValue([
      environment("env-a"),
      environment("env-b"),
    ]);
    vi.mocked(api.fetchSecrets).mockImplementation((envId) => {
      if (envId === "env-a") {
        return first.promise;
      }
      if (envId === "env-b") {
        return second.promise;
      }
      return Promise.resolve([]);
    });

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    await waitFor(() => expect(api.fetchSecrets).toHaveBeenCalledWith("env-a"));

    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    await waitFor(() => expect(api.fetchSecrets).toHaveBeenCalledWith("env-b"));

    await act(async () => {
      second.resolve([secret("secret-b")]);
    });
    expect(await screen.findByRole("button", { name: "secret-b" })).toBeInTheDocument();

    await act(async () => {
      first.resolve([secret("secret-a")]);
    });
    expect(screen.getByRole("button", { name: "secret-b" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "secret-a" })).not.toBeInTheDocument();
  });


  it("shows progress while opening an environment and clears it after success", async () => {
    const secrets = deferred<SecretEntry[]>();
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockReturnValue(secrets.promise);
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    const envButton = await screen.findByRole("button", { name: "env-a" });
    fireEvent.click(envButton);
    expect(await screen.findByText("Opening environment…", { selector: '[role="status"]' })).toHaveTextContent("Opening environment…");
    expect(envButton).toHaveAttribute("aria-busy", "true");
    expect(screen.queryByText("No secrets in this environment.")).not.toBeInTheDocument();

    await act(async () => secrets.resolve([]));
    expect(screen.queryByText("Opening environment…", { selector: '[role="status"]' })).not.toBeInTheDocument();
    expect(screen.getByText("No secrets in this environment.")).toBeInTheDocument();
  });

  it("shows a loading status while the selected project's environments load", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValueOnce([environment("env-a")]);
    const pending = deferred<Environment[]>();
    vi.mocked(api.fetchEnvironments).mockReturnValueOnce(pending.promise);
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    await screen.findByRole("button", { name: "env-a" });

    const projectB = screen.getByRole("button", { name: /project-b/ });
    fireEvent.click(projectB);

    expect(screen.getByText("Loading environments…", { selector: '[role="status"]' })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "env-a" })).not.toBeInTheDocument();
    expect(projectB).toHaveAttribute("aria-busy", "true");

    await act(async () => pending.resolve([environment("env-b")]));
    expect(await screen.findByRole("button", { name: "env-b" })).toBeInTheDocument();
    expect(screen.queryByText("Loading environments…", { selector: '[role="status"]' })).not.toBeInTheDocument();
    expect(projectB).not.toHaveAttribute("aria-busy");
  });

  it("clears the loading status when the selected project's environments fail", async () => {
    vi.mocked(api.fetchEnvironments).mockRejectedValueOnce(new Error("projects unavailable"));
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    expect(screen.getByText("Loading environments…", { selector: '[role="status"]' })).toBeInTheDocument();

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe("projects unavailable");
    expect(screen.queryByText("Loading environments…", { selector: '[role="status"]' })).not.toBeInTheDocument();
  });

  it("stops when the account has no environment grant", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(null);
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    const envButton = await screen.findByRole("button", { name: "env-a" });
    fireEvent.click(envButton);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "you have no key for this environment - ask an admin to share it with you",
    );
    expect(envButton).not.toHaveAttribute("aria-busy");
    expect(vault.openEnvGrant).not.toHaveBeenCalled();
    expect(api.fetchSecrets).not.toHaveBeenCalled();
  });

  it("clears progress when loading the environment grant fails", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockRejectedValue(new Error("grant unavailable"));
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    const envButton = await screen.findByRole("button", { name: "env-a" });
    fireEvent.click(envButton);

    expect(await screen.findByRole("alert")).toHaveTextContent("grant unavailable");
    expect(envButton).not.toHaveAttribute("aria-busy");
    expect(vault.openEnvGrant).not.toHaveBeenCalled();
    expect(api.fetchSecrets).not.toHaveBeenCalled();
  });

  it("stops before fetching secrets when opening the grant fails", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(vault.openEnvGrant).mockImplementation(() => {
      throw new Error("cannot open grant");
    });
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    const envButton = await screen.findByRole("button", { name: "env-a" });
    fireEvent.click(envButton);

    expect(await screen.findByRole("alert")).toHaveTextContent("cannot open grant");
    expect(envButton).not.toHaveAttribute("aria-busy");
    expect(api.fetchSecrets).not.toHaveBeenCalled();
  });

  it("retries an environment after its grant request fails", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant)
      .mockRejectedValueOnce(new Error("grant unavailable"))
      .mockResolvedValue(new Uint8Array([7]));
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    const envButton = await screen.findByRole("button", { name: "env-a" });
    fireEvent.click(envButton);
    expect(await screen.findByRole("alert")).toHaveTextContent("grant unavailable");

    fireEvent.click(envButton);
    expect(await screen.findByText("No secrets in this environment.")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(envButton).not.toHaveAttribute("aria-busy");
    expect(api.fetchMyGrant).toHaveBeenCalledTimes(2);
    expect(vault.openEnvGrant).toHaveBeenCalledTimes(1);
    expect(api.fetchSecrets).toHaveBeenCalledTimes(1);
  });

  it("keeps progress owned by the latest environment request", async () => {
    const first = deferred<SecretEntry[]>();
    const second = deferred<SecretEntry[]>();
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(api.fetchSecrets).mockImplementation((id) => id === "env-a" ? first.promise : second.promise);
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    await waitFor(() => expect(api.fetchSecrets).toHaveBeenCalledWith("env-a"));
    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    await waitFor(() => expect(api.fetchSecrets).toHaveBeenCalledWith("env-b"));

    await act(async () => first.reject(new Error("stale failure")));
    expect(screen.getByText("Opening environment…", { selector: '[role="status"]' })).toHaveTextContent("Opening environment…");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    await act(async () => second.resolve([]));
    expect(screen.queryByText("Opening environment…", { selector: '[role="status"]' })).not.toBeInTheDocument();
    expect(screen.getByText("No secrets in this environment.")).toBeInTheDocument();
  });

  it("sends only one rotation request when rotate is clicked twice", async () => {
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSnapshot).mockResolvedValue({ revision: 1, secrets: [] });
    vi.mocked(api.fetchHistory).mockResolvedValue([]);
    vi.mocked(api.fetchGrantHolders).mockResolvedValue([]);
    vi.mocked(api.fetchMachineTokens).mockResolvedValue([]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockReturnValue("env-a");
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));

    const rotation = deferred<void>();
    vi.mocked(api.postRotate).mockReturnValue(rotation.promise);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    const rotateButton = await screen.findByRole("button", { name: "Rotate environment key" });

    await act(async () => {
      fireEvent.click(rotateButton);
      fireEvent.click(rotateButton);
    });

    await waitFor(() =>
      expect(api.postRotate).toHaveBeenCalledTimes(1),
    );

    await act(async () => {
      rotation.resolve();
    });
  });

  it("sends only one grant request when share is submitted twice", async () => {
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([
      { userId: "member-a", role: "member", publicKey: new Uint8Array([6]) },
    ]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockReturnValue("env-a");
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.sealGrantTo).mockReturnValue(new Uint8Array([9]));

    const shareRequest = deferred<void>();
    vi.mocked(api.createGrant).mockReturnValue(shareRequest.promise);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    const memberSelect = await screen.findByRole("combobox", { name: /Share this environment with/ });
    fireEvent.change(memberSelect, { target: { value: "member-a" } });
    const shareForm = screen.getByRole("button", { name: "Share" }).closest("form");
    expect(shareForm).not.toBeNull();
    if (shareForm === null) {
      return;
    }

    await act(async () => {
      fireEvent.submit(shareForm);
      fireEvent.submit(shareForm);
    });

    expect(api.createGrant).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Sharing…" })).toBeDisabled();
    expect(memberSelect).toBeDisabled();

    await act(async () => {
      shareRequest.resolve();
    });

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Share" })).toBeEnabled();
    });
    expect(memberSelect).toBeEnabled();
  });

  function mockOrgShareVault(envIds: string[] = ["env-a"]) {
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue(envIds.map((id) => environment(id)));
    vi.mocked(api.fetchMembers).mockResolvedValue([
      { userId: "member-a", role: "member", publicKey: new Uint8Array([6]) },
    ]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.sealGrantTo).mockReturnValue(new Uint8Array([9]));
  }

  async function openEnvAndPickMember(envName: string) {
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: envName }));
    const memberSelect = await screen.findByRole("combobox", {
      name: /Share this environment with/,
    });
    fireEvent.change(memberSelect, { target: { value: "member-a" } });
    const shareForm = screen.getByRole("button", { name: "Share" }).closest("form");
    expect(shareForm).not.toBeNull();
    return shareForm;
  }

  it("shows a share notice when the environment is still selected", async () => {
    mockOrgShareVault();
    const shareRequest = deferred<void>();
    vi.mocked(api.createGrant).mockReturnValue(shareRequest.promise);

    renderVault();
    const shareForm = await openEnvAndPickMember("env-a");
    if (shareForm === null) {
      return;
    }

    fireEvent.submit(shareForm);
    expect(api.createGrant).toHaveBeenCalledTimes(1);

    await act(async () => {
      shareRequest.resolve();
    });

    expect(await screen.findByText("shared this environment with member-a", { selector: '[role="status"] *' })).toHaveTextContent("shared this environment with member-a");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("does not show a share notice after switching environments", async () => {
    mockOrgShareVault(["env-a", "env-b"]);
    const shareRequest = deferred<void>();
    vi.mocked(api.createGrant).mockReturnValue(shareRequest.promise);

    renderVault();
    const shareForm = await openEnvAndPickMember("env-a");
    if (shareForm === null) {
      return;
    }

    fireEvent.submit(shareForm);
    expect(api.createGrant).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    expect(await screen.findByRole("button", { name: "env-b", current: true })).toBeInTheDocument();

    await act(async () => {
      shareRequest.resolve();
    });

    expect(screen.queryByText("shared this environment with member-a")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.createGrant).toHaveBeenCalledTimes(1);
  });

  it("does not show a share error after switching environments", async () => {
    mockOrgShareVault(["env-a", "env-b"]);
    const shareRequest = deferred<void>();
    vi.mocked(api.createGrant).mockReturnValue(shareRequest.promise);

    renderVault();
    const shareForm = await openEnvAndPickMember("env-a");
    if (shareForm === null) {
      return;
    }

    fireEvent.submit(shareForm);
    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    expect(await screen.findByRole("button", { name: "env-b", current: true })).toBeInTheDocument();

    await act(async () => {
      shareRequest.reject(new Error("share failed"));
    });

    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByText("share failed")).not.toBeInTheDocument();
  });

  it("sends only one createShare request when the one-time link button is clicked twice", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretValue).mockReturnValue("super-secret");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([10]),
      fragmentKey: new Uint8Array([11, 12]),
    });

    const shareRequest = deferred<string>();
    vi.mocked(api.createShare).mockReturnValue(shareRequest.promise);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    const createButton = await screen.findByRole("button", { name: "Create one-time share link" });

    await act(async () => {
      fireEvent.click(createButton);
      fireEvent.click(createButton);
    });

    expect(api.createShare).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("button", { name: "Creating…" })).toBeDisabled();

    await act(async () => {
      shareRequest.resolve("share-token");
    });

    const fragment = bytesToUrlSafeB64(new Uint8Array([11, 12]));
    expect(await screen.findByLabelText("Share link (burns after one view):")).toHaveValue(
      `${window.location.origin}/s/share-token#${fragment}`,
    );
    expect(screen.queryByRole("button", { name: /Create one-time share link|Creating…/ })).not.toBeInTheDocument();
  });

  it("restores the one-time link button after a failed createShare", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretValue).mockReturnValue("super-secret");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([10]),
      fragmentKey: new Uint8Array([11, 12]),
    });

    const shareRequest = deferred<string>();
    vi.mocked(api.createShare).mockReturnValue(shareRequest.promise);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create one-time share link" }));

    expect(await screen.findByRole("button", { name: "Creating…" })).toBeDisabled();

    await act(async () => {
      shareRequest.reject(new Error("share failed"));
    });

    expect(await screen.findByRole("alert")).toHaveTextContent("share failed");
    expect(screen.getByRole("button", { name: "Create one-time share link" })).toBeEnabled();
  });

  it("does not show a share notice after switching projects", async () => {
    mockOrgShareVault(["env-a"]);
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
      { id: "project-b", encName: new Uint8Array([1]), orgId: null },
    ]);
    vi.mocked(api.fetchEnvironments).mockImplementation(async (projectId) => {
      if (projectId === "project-a") {
        return [environment("env-a")];
      }
      if (projectId === "project-b") {
        return [environment("env-c")];
      }
      return [];
    });
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    const shareRequest = deferred<void>();
    vi.mocked(api.createGrant).mockReturnValue(shareRequest.promise);

    renderVault();
    const shareForm = await openEnvAndPickMember("env-a");
    if (shareForm === null) {
      return;
    }

    fireEvent.submit(shareForm);
    fireEvent.click(await screen.findByRole("button", { name: /project-b/ }));
    expect(await screen.findByRole("button", { name: "env-c" })).toBeInTheDocument();

    await act(async () => {
      shareRequest.resolve();
    });

    expect(screen.queryByText("shared this environment with member-a")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("renders only live secrets and never decrypts deleted entries", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([
      secret("secret-deleted", true),
      secret("secret-live"),
    ]);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));

    expect(await screen.findByRole("button", { name: "secret-live" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "secret-deleted" })).not.toBeInTheDocument();

    // Check the call arguments too: nameOr() falls back to the id, so visible output alone
    // could hide an unwanted decrypt attempt.
    expect(vault.decryptSecretName).toHaveBeenCalledTimes(1);
    expect(vault.decryptSecretName).toHaveBeenCalledWith(
      new Uint8Array([8]),
      "env-a",
      expect.objectContaining({ id: "secret-live" }),
    );
    expect(vault.decryptSecretName).not.toHaveBeenCalledWith(
      expect.anything(),
      expect.anything(),
      expect.objectContaining({ id: "secret-deleted" }),
    );
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();
  });

  it("shows the empty state when the server returns only deleted entries", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([
      secret("secret-deleted-a", true),
      secret("secret-deleted-b", true),
    ]);

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));

    expect(await screen.findByText("No secrets in this environment.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "secret-deleted-a" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "secret-deleted-b" })).not.toBeInTheDocument();

    expect(vault.decryptSecretName).not.toHaveBeenCalled();
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();
  });

  it("decrypts a live secret value only when its button is selected", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([
      secret("secret-deleted", true),
      secret("secret-live"),
    ]);
    vi.mocked(vault.decryptSecretValue).mockReturnValue("synthetic-value");

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));

    const liveButton = await screen.findByRole("button", { name: "secret-live" });
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();

    fireEvent.click(liveButton);

    expect(await screen.findByDisplayValue("synthetic-value")).toBeInTheDocument();
    expect(vault.decryptSecretValue).toHaveBeenCalledTimes(1);
    expect(vault.decryptSecretValue).toHaveBeenCalledWith(
      new Uint8Array([8]),
      "env-a",
      expect.objectContaining({ id: "secret-live" }),
    );
    expect(vault.decryptSecretValue).not.toHaveBeenCalledWith(
      expect.anything(),
      expect.anything(),
      expect.objectContaining({ id: "secret-deleted" }),
    );
  });
});

describe("VaultView name-decryption fallbacks", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
  });

  it("falls back to a project id without hiding healthy projects", async () => {
    vi.mocked(api.fetchProjects).mockResolvedValue([
      project("project-fallback"),
      project("project-healthy"),
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-next")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => {
      if (id === "project-fallback") {
        throw new Error("cannot decrypt project name");
      }
      return "Healthy project";
    });
    vi.mocked(vault.decryptEnvName).mockReturnValue("Next environment");

    renderVault();

    const fallback = await screen.findByRole("button", { name: /project-fallback/ });
    expect(screen.getByRole("button", { name: /Healthy project/ })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    fireEvent.click(fallback);

    await waitFor(() => expect(api.fetchEnvironments).toHaveBeenCalledWith("project-fallback"));
    expect(await screen.findByRole("button", { name: "Next environment" })).toBeInTheDocument();
  });

  it("falls back to an environment id and opens it by that id", async () => {
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([
      environment("env-fallback"),
      environment("env-healthy"),
    ]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("Project A");
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => {
      if (id === "env-fallback") {
        throw new Error("cannot decrypt environment name");
      }
      return "Healthy environment";
    });

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /Project A/ }));
    const fallback = await screen.findByRole("button", { name: "env-fallback" });
    expect(screen.getByRole("button", { name: "Healthy environment" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    fireEvent.click(fallback);

    await waitFor(() => expect(api.fetchMyGrant).toHaveBeenCalledWith("env-fallback"));
    expect(api.fetchSecrets).toHaveBeenCalledWith("env-fallback");
    expect(await screen.findByText("No secrets in this environment.")).toBeInTheDocument();
  });

  it("falls back to a secret id and defers value decryption until selection", async () => {
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([
      secret("secret-fallback"),
      secret("secret-healthy"),
    ]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("Project A");
    vi.mocked(vault.decryptEnvName).mockReturnValue("Environment A");
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _envId, entry) => {
      if (entry.id === "secret-fallback") {
        throw new Error("cannot decrypt secret name");
      }
      return "Healthy secret";
    });
    vi.mocked(vault.decryptSecretValue).mockReturnValue("dummy-value");

    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /Project A/ }));
    fireEvent.click(await screen.findByRole("button", { name: "Environment A" }));
    const fallback = await screen.findByRole("button", { name: "secret-fallback" });
    expect(screen.getByRole("button", { name: "Healthy secret" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(vault.decryptSecretValue).not.toHaveBeenCalled();

    fireEvent.click(fallback);

    expect(await screen.findByDisplayValue("dummy-value")).toBeInTheDocument();
    expect(vault.decryptSecretValue).toHaveBeenCalledWith(
      new Uint8Array([8]),
      "env-a",
      expect.objectContaining({ id: "secret-fallback" }),
    );
  });
});


describe("VaultView rotation ownership", () => {
  it("does not reopen a rotated environment after the selection changes", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchSnapshot).mockResolvedValue({ revision: 1, secrets: [] });
    vi.mocked(api.fetchHistory).mockResolvedValue([]);
    vi.mocked(api.fetchGrantHolders).mockResolvedValue([]);
    vi.mocked(api.fetchMachineTokens).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    const rotation = deferred<void>();
    vi.mocked(api.postRotate).mockReturnValue(rotation.promise);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "Rotate environment key" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledOnce());
    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "env-b" })).toHaveAttribute("aria-current", "true"));
    await act(async () => rotation.resolve());
    expect(screen.getByRole("button", { name: "env-b" })).toHaveAttribute("aria-current", "true");
    expect(api.fetchMyGrant).toHaveBeenCalledTimes(2);
  });

  it("ignores a late rotation error after the selection changes", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchSnapshot).mockResolvedValue({ revision: 1, secrets: [] });
    vi.mocked(api.fetchHistory).mockResolvedValue([]);
    vi.mocked(api.fetchGrantHolders).mockResolvedValue([]);
    vi.mocked(api.fetchMachineTokens).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    const rotation = deferred<void>();
    vi.mocked(api.postRotate).mockReturnValue(rotation.promise);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "Rotate environment key" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledOnce());
    fireEvent.click(screen.getByRole("button", { name: "env-b" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "env-b" })).toHaveAttribute("aria-current", "true"));
    await act(async () => rotation.reject(new Error("stale rotation failure")));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "env-b" })).toHaveAttribute("aria-current", "true");
  });

  it("reloads and reports success when the rotated environment stays selected", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchProjects).mockResolvedValue([
      { id: "project-a", encName: new Uint8Array([1]), orgId: "org-1" },
    ]);
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchSnapshot).mockResolvedValue({ revision: 1, secrets: [] });
    vi.mocked(api.fetchHistory).mockResolvedValue([]);
    vi.mocked(api.fetchGrantHolders).mockResolvedValue([]);
    vi.mocked(api.fetchMachineTokens).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    const rotation = deferred<void>();
    vi.mocked(api.postRotate).mockReturnValue(rotation.promise);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    await waitFor(() => expect(api.fetchMyGrant).toHaveBeenCalledTimes(1));
    fireEvent.click(await screen.findByRole("button", { name: "Rotate environment key" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledOnce());
    await act(async () => rotation.resolve());

    await waitFor(() => expect(api.fetchMyGrant).toHaveBeenCalledTimes(2));
    expect(await screen.findByText("environment key rotated", { selector: '[role="status"] *' })).toHaveTextContent("environment key rotated");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "env-a" })).toHaveAttribute("aria-current", "true");
  });
});


describe("VaultView project loading recovery", () => {
  it("retries a failed project load without re-unlocking", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects)
      .mockRejectedValueOnce(new Error("projects unavailable"))
      .mockResolvedValueOnce([project("project-recovered")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);

    renderVault();

    expect(await screen.findByRole("alert")).toHaveTextContent("projects unavailable");
    fireEvent.click(screen.getByRole("button", { name: "Retry projects" }));
    expect(await screen.findByRole("button", { name: /project-recovered/ })).toBeInTheDocument();
    expect(api.fetchProjects).toHaveBeenCalledTimes(2);
  });

  it("retries a failed direct environment lookup without leaving the URL", async () => {
    vi.resetAllMocks();
    const linked = { id: "proj-1", encName: new Uint8Array([1]), orgId: "o1" };
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([linked]);
    vi.mocked(api.fetchEnvironmentProject)
      .mockRejectedValueOnce(new Error("Could not open the environment (503)."))
      .mockResolvedValueOnce("proj-1");
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("e1")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));

    render(
      <VaultView
        master={new Uint8Array(32)}
        encPrivateKeys={new Uint8Array([9])}
        onLogout={vi.fn()}
        destination={{ kind: "environment", orgId: "o1", envId: "e1" }}
      />,
    );

    expect(await screen.findByRole("heading", { name: "Requested environment" })).toBeInTheDocument();
    expect(await screen.findByRole("alert")).toHaveTextContent("Could not open the environment (503).");
    expect(api.fetchEnvironmentProject).toHaveBeenCalledExactlyOnceWith("o1", "e1");
    expect(screen.getByRole("link", { name: "Back to vault" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByText("proj-1 / e1")).toBeInTheDocument();
    expect(await screen.findByText("No secrets in this environment.")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.fetchEnvironmentProject).toHaveBeenCalledTimes(2);
    expect(api.fetchEnvironmentProject).toHaveBeenNthCalledWith(2, "o1", "e1");
  });
});


describe("VaultView independent initial loads", () => {
  it("loads personal projects when organisation discovery fails", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockRejectedValue(new Error("offline"));
    vi.mocked(api.fetchProjects).mockResolvedValue([project("personal-a")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);

    renderVault();

    expect(await screen.findByRole("button", { name: /personal-a/ })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("organisations unavailable: offline");
    expect(api.fetchProjects).toHaveBeenCalledOnce();
  });
});


describe("VaultView navigation ordering", () => {
  it("sorts projects and environments by decrypted display name", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-b"), project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-b"), environment("env-a")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);

    renderVault();

    const projects = screen.getByRole("heading", { name: "Projects" }).parentElement!;
    await screen.findByRole("button", { name: /project-a/ });
    expect([...projects.querySelectorAll("button")].map((button) => button.textContent)).toEqual([
      "project-apersonal",
      "project-bpersonal",
    ]);
    fireEvent.click(screen.getByRole("button", { name: /project-a/ }));
    await screen.findByRole("button", { name: "env-a" });
    const environments = screen.getByRole("heading", { name: "Environments" });
    expect([...environments.parentElement!.querySelectorAll("button")].map((button) => button.textContent))
      .toEqual(["env-a", "env-b"]);
  });
});

describe("VaultView secret copying", () => {
  const value = "  first line\nsecond line  ";
  let clipboardDescriptor: PropertyDescriptor | undefined;

  beforeEach(() => {
    vi.resetAllMocks();
    clipboardDescriptor = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _env, entry) => entry.id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.decryptSecretValue).mockReturnValue(value);
  });

  afterEach(() => {
    if (clipboardDescriptor) {
      Object.defineProperty(navigator, "clipboard", clipboardDescriptor);
    } else {
      Reflect.deleteProperty(navigator, "clipboard");
    }
  });

  async function revealSecret() {
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    return screen.getByRole("textbox", { name: "secret-a" });
  }

  it("copies the exact revealed value only after explicit activation", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    expect(await revealSecret()).toHaveValue(value);
    expect(writeText).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));
    expect(await screen.findByText("Secret copied.", { selector: '[role="status"]' })).toHaveTextContent("Secret copied.");
    expect(writeText).toHaveBeenCalledWith(value);
  });

  it("keeps the value available when the clipboard API is missing", async () => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });

    const textarea = await revealSecret();
    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));

    expect(await screen.findByText("Copy failed. Select the value above and copy it manually.", {
      selector: '[role="status"]',
    })).toBeInTheDocument();
    expect(screen.queryByText("Secret copied.")).not.toBeInTheDocument();
    expect(textarea).toHaveValue(value);
    expect(textarea).toBeEnabled();
    expect(screen.getByRole("button", { name: "Copy secret" })).toBeEnabled();
  });

  it("keeps the value available when the clipboard write method is missing", async () => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: {} });

    const textarea = await revealSecret();
    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));

    expect(await screen.findByText("Copy failed. Select the value above and copy it manually.", {
      selector: '[role="status"]',
    })).toBeInTheDocument();
    expect(screen.queryByText("Secret copied.")).not.toBeInTheDocument();
    expect(textarea).toHaveValue(value);
    expect(textarea).toBeEnabled();
    expect(screen.getByRole("button", { name: "Copy secret" })).toBeEnabled();
  });

  it("keeps the value available after a clipboard write rejects", async () => {
    const writeText = vi.fn().mockRejectedValue(new Error("permission denied"));
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    const textarea = await revealSecret();
    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));

    expect(await screen.findByText("Copy failed. Select the value above and copy it manually.", {
      selector: '[role="status"]',
    })).toBeInTheDocument();
    expect(screen.queryByText("Secret copied.")).not.toBeInTheDocument();
    expect(textarea).toHaveValue(value);
    expect(textarea).toBeEnabled();
    expect(writeText).toHaveBeenCalledExactlyOnceWith(value);
    expect(screen.getByRole("button", { name: "Copy secret" })).toBeEnabled();
  });

  it("clears failure guidance and copies the same value on retry", async () => {
    const retry = deferred<void>();
    const writeText = vi.fn()
      .mockRejectedValueOnce(new Error("permission denied"))
      .mockImplementationOnce(() => retry.promise);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    const textarea = await revealSecret();
    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));
    expect(await screen.findByText("Copy failed. Select the value above and copy it manually.", {
      selector: '[role="status"]',
    })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Copy secret" }));
    expect(screen.queryByText("Copy failed. Select the value above and copy it manually.")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copying…" })).toBeDisabled();
    expect(writeText).toHaveBeenCalledTimes(2);
    expect(writeText).toHaveBeenNthCalledWith(1, value);
    expect(writeText).toHaveBeenNthCalledWith(2, value);
    expect(textarea).toHaveValue(value);

    await act(async () => retry.resolve());
    expect(await screen.findByText("Secret copied.", { selector: '[role="status"]' })).toBeInTheDocument();
    expect(screen.queryByText("Copy failed. Select the value above and copy it manually.")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy secret" })).toBeEnabled();
  });
});

describe("VaultView copying from a secret row", () => {
  const value = "row-only first line\nrow-only second line";
  let clipboardDescriptor: PropertyDescriptor | undefined;

  beforeEach(() => {
    vi.resetAllMocks();
    clipboardDescriptor = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a"), secret("secret-b")]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _env, entry) => entry.id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.decryptSecretValue).mockImplementation((_key, _env, entry) =>
      entry.id === "secret-a" ? value : "other value",
    );
  });

  afterEach(() => {
    if (clipboardDescriptor) {
      Object.defineProperty(navigator, "clipboard", clipboardDescriptor);
    } else {
      Reflect.deleteProperty(navigator, "clipboard");
    }
  });

  async function openSecrets() {
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    return screen.findByRole("button", { name: "Copy secret-a" });
  }

  function expectValueNeverShown() {
    expect(document.body.textContent).not.toContain("row-only");
    expect(screen.queryByRole("textbox", { name: "secret-a" })).not.toBeInTheDocument();
    for (const field of document.querySelectorAll("textarea, input")) {
      expect((field as HTMLInputElement).value).not.toContain("row-only");
    }
  }

  it("copies the exact value without revealing it and keeps focus on the control", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    const copy = await openSecrets();
    expect(screen.getByRole("button", { name: "Copy secret-b" })).toBeInTheDocument();
    // the status region is there, empty, before anything is copied, so
    // screen readers announce the result as a change
    const status = document.querySelector(".row-copy-status");
    expect(status).toHaveAttribute("role", "status");
    expect(status).toBeEmptyDOMElement();
    copy.focus();
    fireEvent.click(copy);

    expect(await screen.findByText("Copied secret-a.", { selector: '[role="status"]' })).toBe(status);
    expect(writeText).toHaveBeenCalledExactlyOnceWith(value);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Copy secret-a" }));
    expect(screen.getByRole("button", { name: "secret-a" })).not.toHaveAttribute("aria-current");
    expectValueNeverShown();
  });

  it.each([
    ["the clipboard API is missing", () => undefined],
    ["the write method is missing", () => ({})],
    ["the write rejects", () => ({ writeText: vi.fn().mockRejectedValue(new Error("permission denied")) })],
  ])("offers a retry or Reveal without showing the value when %s", async (_case, clipboard) => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: clipboard() });

    fireEvent.click(await openSecrets());

    expect(await screen.findByText(
      "Could not copy secret-a. Try again, or open it to reveal and copy the value yourself.",
      { selector: '[role="status"]' },
    )).toBeInTheDocument();
    expect(screen.queryByText("Copied secret-a.")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy secret-a" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "secret-a" })).toBeEnabled();
    expectValueNeverShown();
  });

  it("clears the failure and copies on retry", async () => {
    const retry = deferred<void>();
    const writeText = vi.fn()
      .mockRejectedValueOnce(new Error("permission denied"))
      .mockImplementationOnce(() => retry.promise);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    fireEvent.click(await openSecrets());
    expect(await screen.findByText(/Could not copy secret-a/)).toBeInTheDocument();

    const copyA = screen.getByRole("button", { name: "Copy secret-a" });
    copyA.focus();
    fireEvent.click(copyA);
    expect(screen.queryByText(/Could not copy secret-a/)).not.toBeInTheDocument();
    // busy, but still focusable: aria-disabled, not disabled
    expect(copyA).toHaveAttribute("aria-disabled", "true");
    expect(copyA).not.toBeDisabled();
    expect(document.activeElement).toBe(copyA);
    expect(screen.getByRole("button", { name: "Copy secret-b" })).toHaveAttribute("aria-disabled", "true");
    // a click while busy starts no second copy
    fireEvent.click(screen.getByRole("button", { name: "Copy secret-b" }));
    expect(writeText).toHaveBeenCalledTimes(2);

    await act(async () => retry.resolve());
    expect(await screen.findByText("Copied secret-a.")).toBeInTheDocument();
    expect(writeText).toHaveBeenNthCalledWith(2, value);
    expect(writeText).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("button", { name: "Copy secret-a" })).not.toHaveAttribute("aria-disabled");
    expectValueNeverShown();
  });
});

describe("VaultView share-link copying", () => {
  const fragmentKey = new Uint8Array([11, 12]);
  const shareLink = () =>
    `${window.location.origin}/s/share-token#${bytesToUrlSafeB64(fragmentKey)}`;
  let clipboardDescriptor: PropertyDescriptor | undefined;

  beforeEach(() => {
    vi.resetAllMocks();
    clipboardDescriptor = Object.getOwnPropertyDescriptor(navigator, "clipboard");
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a"), secret("secret-b")]);
    vi.mocked(api.createShare).mockResolvedValue("share-token");
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _env, entry) => entry.id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.decryptSecretValue).mockReturnValue("super-secret");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([10]),
      fragmentKey,
    });
  });

  afterEach(() => {
    if (clipboardDescriptor) {
      Object.defineProperty(navigator, "clipboard", clipboardDescriptor);
    } else {
      Reflect.deleteProperty(navigator, "clipboard");
    }
  });

  async function createShareLink() {
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));
    const linkField = await screen.findByLabelText("Share link (burns after one view):");
    expect(linkField).toHaveValue(shareLink());
    return linkField;
  }

  it("copies the full share URL only after explicit activation", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    const linkField = await createShareLink();
    expect(writeText).not.toHaveBeenCalled();
    expect(api.createShare).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Copy share link" }));
    expect(await screen.findByText("Share link copied.", { selector: '[role="status"]' })).toBeInTheDocument();
    expect(writeText).toHaveBeenCalledExactlyOnceWith(shareLink());
    expect(api.createShare).toHaveBeenCalledTimes(1);
    expect(linkField).toHaveValue(shareLink());
    expect(screen.queryByText("Secret copied.")).not.toBeInTheDocument();
  });

  it("keeps the link available when the clipboard API is missing", async () => {
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: undefined });

    const linkField = await createShareLink();
    fireEvent.click(screen.getByRole("button", { name: "Copy share link" }));

    expect(
      await screen.findByText("Copy failed. Select the share link above and copy it manually.", {
        selector: '[role="status"]',
      }),
    ).toBeInTheDocument();
    expect(screen.queryByText("Share link copied.")).not.toBeInTheDocument();
    expect(linkField).toHaveValue(shareLink());
    expect(screen.getByRole("button", { name: "Copy share link" })).toBeEnabled();
  });

  it("keeps the link available after a clipboard write rejects and allows retry", async () => {
    const retry = deferred<void>();
    const writeText = vi
      .fn()
      .mockRejectedValueOnce(new Error("permission denied"))
      .mockImplementationOnce(() => retry.promise);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    const linkField = await createShareLink();
    fireEvent.click(screen.getByRole("button", { name: "Copy share link" }));
    expect(
      await screen.findByText("Copy failed. Select the share link above and copy it manually.", {
        selector: '[role="status"]',
      }),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Copy share link" }));
    expect(
      screen.queryByText("Copy failed. Select the share link above and copy it manually."),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copying…" })).toBeDisabled();
    expect(writeText).toHaveBeenCalledTimes(2);
    expect(writeText).toHaveBeenNthCalledWith(1, shareLink());
    expect(writeText).toHaveBeenNthCalledWith(2, shareLink());
    expect(api.createShare).toHaveBeenCalledTimes(1);
    expect(linkField).toHaveValue(shareLink());

    await act(async () => retry.resolve());
    expect(await screen.findByText("Share link copied.", { selector: '[role="status"]' })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Copy share link" })).toBeEnabled();
  });

  it("does not show stale link-copy feedback after switching secrets", async () => {
    const writeText = vi.fn().mockReturnValue(deferred<void>().promise);
    Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });

    await createShareLink();
    fireEvent.click(screen.getByRole("button", { name: "Copy share link" }));
    expect(screen.getByRole("button", { name: "Copying…" })).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "secret-b" }));
    expect(screen.queryByLabelText("Share link (burns after one view):")).not.toBeInTheDocument();
    expect(screen.queryByText("Share link copied.")).not.toBeInTheDocument();
    expect(
      screen.queryByText("Copy failed. Select the share link above and copy it manually."),
    ).not.toBeInTheDocument();
    expect(api.createShare).toHaveBeenCalledTimes(1);
  });
});

describe("VaultView secret hiding", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(vault.decryptProjectName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _envId, entry) => entry.id);
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
  });
  it("hides a revealed secret, returns focus, and allows revealing it again", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    const secretButton = await screen.findByRole("button", { name: "secret-a" });

    fireEvent.click(secretButton);
    expect(screen.getByDisplayValue("secret-value")).toBeInTheDocument();
    expect(secretButton).toHaveAttribute("aria-current", "true");

    fireEvent.click(screen.getByRole("button", { name: "Hide secret" }));
    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(secretButton).not.toHaveAttribute("aria-current");
    expect(secretButton).toHaveFocus();

    fireEvent.click(secretButton);
    expect(screen.getByDisplayValue("secret-value")).toBeInTheDocument();
  });

  it("keeps a newly revealed secret selected after an older share finishes", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a"), secret("secret-b")]);
    vi.mocked(vault.decryptSecretName).mockImplementation((_key, _env, entry) => entry.id);
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([1]), fragmentKey: new Uint8Array([2]),
    });
    const shareRequest = deferred<string>();
    vi.mocked(api.createShare).mockReturnValue(shareRequest.promise);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));
    await waitFor(() => expect(api.createShare).toHaveBeenCalledOnce());

    const secretB = screen.getByRole("button", { name: "secret-b" });
    fireEvent.click(secretB);
    await act(async () => shareRequest.resolve("late-token"));

    expect(secretB).toHaveAttribute("aria-current", "true");
    expect(screen.queryByDisplayValue(/late-token/)).not.toBeInTheDocument();
    expect(screen.getByDisplayValue("secret-value")).toBeInTheDocument();
  });

  it("does not restore a hidden secret when a pending share finishes", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([1]),
      fragmentKey: new Uint8Array([2]),
    });
    const shareRequest = deferred<string>();
    vi.mocked(api.createShare).mockReturnValue(shareRequest.promise);

    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    fireEvent.click(await screen.findByRole("button", { name: "secret-a" }));
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));
    await waitFor(() => expect(api.createShare).toHaveBeenCalledOnce());

    fireEvent.click(screen.getByRole("button", { name: "Hide secret" }));
    await act(async () => shareRequest.resolve("late-token"));

    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(screen.queryByDisplayValue(/late-token/)).not.toBeInTheDocument();
  });

  async function revealSecretA() {
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
    const secretButton = await screen.findByRole("button", { name: "secret-a" });
    fireEvent.click(secretButton);
    return secretButton;
  }

  it("hides the panel with Escape from the value field and returns focus", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");

    const secretButton = await revealSecretA();
    const value = screen.getByDisplayValue("secret-value");
    expect(screen.getByText("Press Escape to hide this secret.")).toBeInTheDocument();
    expect(secretButton).toHaveAttribute("aria-current", "true");

    fireEvent.keyDown(value, { key: "Escape" });

    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(screen.queryByText("Press Escape to hide this secret.")).not.toBeInTheDocument();
    expect(secretButton).not.toHaveAttribute("aria-current");
    expect(secretButton).toHaveFocus();

    fireEvent.click(secretButton);
    expect(screen.getByDisplayValue("secret-value")).toBeInTheDocument();
  });

  it("hides a generated share link with Escape from the link field", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([1]),
      fragmentKey: new Uint8Array([2]),
    });
    vi.mocked(api.createShare).mockResolvedValue("share-token");

    const secretButton = await revealSecretA();
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));
    const link = await screen.findByLabelText("Share link (burns after one view):");

    fireEvent.keyDown(link, { key: "Escape" });

    expect(screen.queryByLabelText("Share link (burns after one view):")).not.toBeInTheDocument();
    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(secretButton).not.toHaveAttribute("aria-current");
    expect(secretButton).toHaveFocus();
  });

  it("hides the panel with Escape from a button inside it", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");

    const secretButton = await revealSecretA();
    fireEvent.keyDown(screen.getByRole("button", { name: "Copy secret" }), { key: "Escape" });

    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(secretButton).not.toHaveAttribute("aria-current");
    expect(secretButton).toHaveFocus();
  });

  it("does not hide the panel when Escape is pressed in secret search", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");

    const secretButton = await revealSecretA();
    const search = screen.getByRole("searchbox", { name: "Search secret names" });
    fireEvent.keyDown(search, { key: "Escape" });

    expect(screen.getByDisplayValue("secret-value")).toBeInTheDocument();
    expect(secretButton).toHaveAttribute("aria-current", "true");
    expect(screen.getByRole("button", { name: "Hide secret" })).toBeInTheDocument();
  });

  it("does not restore a panel dismissed with Escape when a pending share finishes", async () => {
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchSecrets).mockResolvedValue([secret("secret-a")]);
    vi.mocked(vault.decryptSecretName).mockReturnValue("secret-a");
    vi.mocked(vault.decryptSecretValue).mockReturnValue("secret-value");
    vi.mocked(vault.sealForShare).mockReturnValue({
      encBlob: new Uint8Array([1]),
      fragmentKey: new Uint8Array([2]),
    });
    const shareRequest = deferred<string>();
    vi.mocked(api.createShare).mockReturnValue(shareRequest.promise);

    const secretButton = await revealSecretA();
    fireEvent.click(screen.getByRole("button", { name: "Create one-time share link" }));
    await waitFor(() => expect(api.createShare).toHaveBeenCalledOnce());

    fireEvent.keyDown(screen.getByDisplayValue("secret-value"), { key: "Escape" });
    await act(async () => shareRequest.resolve("late-token"));

    expect(screen.queryByDisplayValue("secret-value")).not.toBeInTheDocument();
    expect(screen.queryByDisplayValue(/late-token/)).not.toBeInTheDocument();
    expect(secretButton).not.toHaveAttribute("aria-current");
  });
});

describe("VaultView empty states", () => {
  it("does not show an empty-projects message while projects are loading", async () => {
    vi.resetAllMocks();
    const request = deferred<Project[]>();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockReturnValue(request.promise);
    renderVault();

    expect(await screen.findByText("Loading…")).toBeInTheDocument();
    expect(screen.queryByText(/No synced projects are available/)).not.toBeInTheDocument();

    await act(async () => request.resolve([]));
    expect(await screen.findByText(/No synced projects are available/)).toBeInTheDocument();
  });

  it("shows a project-load error without claiming the account is empty", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockRejectedValue(new Error("projects unavailable"));
    renderVault();

    expect(await screen.findByRole("alert")).toHaveTextContent("projects unavailable");
    expect(screen.queryByText(/No synced projects are available/)).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry projects" })).toBeInTheDocument();
  });

  it("explains a successfully loaded empty project list", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([]);
    renderVault();

    expect(
      await screen.findByText(/No synced projects are available for this account/),
    ).toBeInTheDocument();
    expect(screen.getByText("sotto login")).toBeInTheDocument();
    expect(screen.getByText("sotto push")).toBeInTheDocument();
    expect(screen.queryByText("Loading…")).not.toBeInTheDocument();
  });

  it("explains a successfully loaded empty environment list", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([project("project-a")]);
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(api.fetchEnvironments).mockResolvedValue([]);
    renderVault();

    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    expect(
      await screen.findByText("No environments are available in this project."),
    ).toBeInTheDocument();
  });

  it("keeps the Cloud billing and recovery link available with no projects or organisations", async () => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([]);
    vi.mocked(api.fetchProjects).mockResolvedValue([]);
    renderVault();

    expect(
      await screen.findByText(/No synced projects are available for this account/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("link", { name: "Manage Cloud billing and recovery" }),
    ).toHaveAttribute("href", "/cloud");
  });
});

describe("VaultView assisted removal", () => {
  const permanent: api.GrantDeadline = {
    userId: "owner", grantGeneration: 1, deadlineRevision: 4, deadlineAt: null, status: "permanent",
  };
  const scheduled: api.GrantDeadline = {
    userId: "member-a", grantGeneration: 2, deadlineRevision: 1,
    deadlineAt: "2099-12-01T10:00:00Z", status: "scheduled",
  };
  const overdue: api.GrantDeadline = {
    userId: "member-b", grantGeneration: 3, deadlineRevision: 2,
    deadlineAt: "2020-12-01T10:00:00Z", status: "overdue",
  };

  beforeEach(() => {
    vi.resetAllMocks();
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "owner", encOrgKey: null },
    ]);
    vi.mocked(api.fetchProjects).mockResolvedValue([{ ...project("project-a"), orgId: "org-1" }]);
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a")]);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(new Uint8Array([7]));
    vi.mocked(api.fetchSecrets).mockResolvedValue([]);
    vi.mocked(api.fetchMembers).mockResolvedValue([permanent, scheduled, overdue].map((grant, index) => ({
      userId: grant.userId, role: grant.userId === "owner" ? "owner" : "member",
      publicKey: new Uint8Array([index + 1]),
    })));
    vi.mocked(vault.decryptProjectName).mockReturnValue("project-a");
    vi.mocked(vault.decryptEnvName).mockReturnValue("env-a");
    vi.mocked(vault.openEnvGrant).mockReturnValue(new Uint8Array([8]));
    vi.mocked(api.fetchGrantDeadlines).mockResolvedValue([permanent, scheduled, overdue]);
    vi.mocked(api.fetchGrantHolders).mockResolvedValue([permanent.userId, scheduled.userId, overdue.userId]);
    vi.mocked(api.fetchSnapshot).mockResolvedValue({ revision: 7, secrets: [secret("current")] });
    vi.mocked(api.fetchHistory).mockResolvedValue([
      { secretId: "current", version: 1, encDataKey: new Uint8Array([4]) },
    ]);
    vi.mocked(api.fetchMachineTokens).mockResolvedValue([
      { tokenId: "ci", name: "CI", publicKey: new Uint8Array([4]) },
    ]);
    vi.mocked(vault.rewrapDataKey).mockReturnValue(new Uint8Array([8]));
    vi.mocked(vault.sealGrantTo).mockImplementation((key) => key);
  });

  async function openEnvironment() {
    renderVault();
    fireEvent.click(await screen.findByRole("button", { name: /project-a/ }));
    fireEvent.click(await screen.findByRole("button", { name: "env-a" }));
  }

  it("labels holder grants by server status and keeps removal explicit", async () => {
    await openEnvironment();
    expect(await screen.findByText(/Removal overdue/)).toBeInTheDocument();
    expect(screen.getByText(/Removal scheduled/)).toBeInTheDocument();
    expect(screen.getByText(/Permanent access/)).toBeInTheDocument();
    expect(screen.getByText(/Access continues until/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Remove access for member-b" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Remove access for member-a" })).toBeNull();
    expect(api.postRotate).not.toHaveBeenCalled();
  });

  it("writes absolute UTC deadlines with the displayed revision and cancels with null", async () => {
    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Edit deadline for member-a" }));
    const field = screen.getByLabelText("Removal deadline (UTC) for member-a");
    expect(field).toHaveValue("2099-12-01T10:00");
    fireEvent.change(field, { target: { value: "2099-12-10T18:45" } });
    const updated = { ...scheduled, deadlineRevision: 2, deadlineAt: "2099-12-10T18:45:00Z" };
    const cancelled = { ...updated, deadlineRevision: 3, deadlineAt: null, status: "permanent" } as const;
    vi.mocked(api.putGrantDeadline).mockResolvedValueOnce(updated).mockResolvedValueOnce(cancelled);
    vi.mocked(api.fetchGrantDeadlines)
      .mockResolvedValueOnce([permanent, updated, overdue])
      .mockResolvedValueOnce([permanent, cancelled, overdue]);
    fireEvent.click(screen.getByRole("button", { name: "Save deadline" }));
    await waitFor(() => expect(api.putGrantDeadline).toHaveBeenCalledWith(
      "env-a", scheduled, "2099-12-10T18:45:00.000Z",
    ));
    await screen.findByRole("button", { name: "Edit deadline for member-a" });
    fireEvent.click(screen.getByRole("button", { name: "Cancel deadline for member-a" }));
    await waitFor(() => expect(api.putGrantDeadline).toHaveBeenLastCalledWith(
      "env-a", expect.objectContaining({ userId: "member-a", deadlineRevision: 2 }), null,
    ));
    expect(await screen.findByRole("button", { name: "Set deadline for member-a" })).toBeInTheDocument();
    expect(api.postRotate).not.toHaveBeenCalled();
  });

  it("keeps deadline rows when a refresh fails during a successful save", async () => {
    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Edit deadline for member-a" }));
    const refresh = deferred<api.GrantDeadline[]>();
    const save = deferred<api.GrantDeadline>();
    vi.mocked(api.fetchGrantDeadlines).mockReturnValueOnce(refresh.promise);
    vi.mocked(api.putGrantDeadline).mockReturnValueOnce(save.promise);

    fireEvent.click(screen.getByRole("button", { name: "Refresh deadlines" }));
    await waitFor(() => expect(api.fetchGrantDeadlines).toHaveBeenCalledTimes(2));
    fireEvent.click(screen.getByRole("button", { name: "Save deadline" }));
    expect(api.putGrantDeadline).toHaveBeenCalledOnce();

    const updated = { ...scheduled, deadlineRevision: 2 };
    const cancelled = { ...updated, deadlineRevision: 3, deadlineAt: null, status: "permanent" } as const;
    vi.mocked(api.fetchGrantDeadlines)
      .mockResolvedValueOnce([permanent, updated, overdue])
      .mockResolvedValueOnce([permanent, cancelled, overdue]);
    await act(async () => refresh.reject(new Error("Deadline refresh failed.")));
    await act(async () => save.resolve(updated));
    expect(screen.getByText("Removal deadline saved.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit deadline for member-a" })).toBeEnabled();
    expect(screen.getByText(/Removal overdue/)).toBeInTheDocument();
    expect(screen.queryByText("Deadline refresh failed.")).not.toBeInTheDocument();
    vi.mocked(api.putGrantDeadline).mockResolvedValueOnce(cancelled);
    fireEvent.click(screen.getByRole("button", { name: "Cancel deadline for member-a" }));
    expect(api.putGrantDeadline).toHaveBeenLastCalledWith(
      "env-a", expect.objectContaining({ deadlineRevision: 2 }), null,
    );
    expect(await screen.findByRole("button", { name: "Set deadline for member-a" })).toBeEnabled();
  });

  it("reloads newly shared holders when saving a deadline invalidates the share refresh", async () => {
    const shareRefresh = deferred<api.GrantDeadline[]>();
    const save = deferred<api.GrantDeadline>();
    const newHolder: api.GrantDeadline = {
      userId: "member-c", grantGeneration: 4, deadlineRevision: null, deadlineAt: null, status: "permanent",
    };
    const updated = { ...scheduled, deadlineRevision: 2, deadlineAt: "2099-12-10T18:45:00Z" };
    vi.mocked(api.fetchMembers).mockResolvedValue([
      { userId: "member-c", role: "member", publicKey: new Uint8Array([5]) },
    ]);
    vi.mocked(api.createGrant).mockResolvedValueOnce(undefined);
    vi.mocked(api.putGrantDeadline).mockReturnValueOnce(save.promise);

    await openEnvironment();
    await screen.findByRole("button", { name: "Edit deadline for member-a" });
    vi.mocked(api.fetchGrantDeadlines)
      .mockReturnValueOnce(shareRefresh.promise)
      .mockResolvedValueOnce([permanent, updated, overdue, newHolder]);
    const recipient = await screen.findByRole("combobox", { name: /Share this environment with/ });
    fireEvent.change(recipient, { target: { value: "member-c" } });
    fireEvent.click(screen.getByRole("button", { name: "Share" }));
    await waitFor(() => expect(api.fetchGrantDeadlines).toHaveBeenCalledTimes(2));

    fireEvent.click(screen.getByRole("button", { name: "Edit deadline for member-a" }));
    fireEvent.change(screen.getByLabelText("Removal deadline (UTC) for member-a"), {
      target: { value: "2099-12-10T18:45" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save deadline" }));
    expect(api.putGrantDeadline).toHaveBeenCalledWith("env-a", scheduled, "2099-12-10T18:45:00.000Z");

    await act(async () => save.resolve(updated));
    await act(async () => shareRefresh.resolve([permanent, scheduled, overdue, newHolder]));
    expect(screen.getByText("Removal deadline saved.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Set deadline for member-c" })).toBeEnabled();
    expect(api.fetchGrantDeadlines).toHaveBeenNthCalledWith(3, "env-a");
    fireEvent.click(screen.getByRole("button", { name: "Edit deadline for member-a" }));
    expect(screen.getByLabelText("Removal deadline (UTC) for member-a")).toHaveValue("2099-12-10T18:45");
  });

  it.each(["env-a", "env-b"])("scopes the refresh after a pending share to %s", async (selected) => {
    const share = deferred<void>();
    const newHolder: api.GrantDeadline = {
      userId: "member-c", grantGeneration: 4, deadlineRevision: null, deadlineAt: null, status: "permanent",
    };
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(api.fetchMembers).mockResolvedValue([
      { userId: "member-c", role: "member", publicKey: new Uint8Array([5]) },
    ]);
    vi.mocked(api.createGrant).mockReturnValueOnce(share.promise);

    await openEnvironment();
    const recipient = await screen.findByRole("combobox", { name: /Share this environment with/ });
    fireEvent.change(recipient, { target: { value: "member-c" } });
    fireEvent.click(screen.getByRole("button", { name: "Share" }));
    expect(api.createGrant).toHaveBeenCalledOnce();

    fireEvent.click(screen.getByRole("button", { name: selected }));
    await waitFor(() => expect(api.fetchGrantDeadlines).toHaveBeenNthCalledWith(2, selected));
    await screen.findByRole("button", { name: "Edit deadline for member-a" });
    vi.mocked(api.fetchGrantDeadlines).mockResolvedValue([permanent, scheduled, overdue, newHolder]);
    await act(async () => share.resolve());

    if (selected === "env-a") {
      expect(screen.getByRole("button", { name: "Set deadline for member-c" })).toBeEnabled();
      expect(api.fetchGrantDeadlines).toHaveBeenNthCalledWith(3, "env-a");
    } else {
      expect(api.fetchGrantDeadlines).toHaveBeenCalledTimes(2);
      expect(screen.queryByText("member-c", { selector: "strong" })).not.toBeInTheDocument();
    }
    expect(screen.queryByText("shared this environment with member-c")).not.toBeInTheDocument();
  });

  it.each(["env-a", "env-b"])("scopes the refresh after a pending deadline save to %s", async (selected) => {
    const save = deferred<api.GrantDeadline>();
    const updated = { ...scheduled, deadlineRevision: 2, deadlineAt: "2099-12-10T18:45:00Z" };
    vi.mocked(api.fetchEnvironments).mockResolvedValue([environment("env-a"), environment("env-b")]);
    vi.mocked(vault.decryptEnvName).mockImplementation((_key, id) => id);
    vi.mocked(api.putGrantDeadline).mockReturnValueOnce(save.promise);

    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Edit deadline for member-a" }));
    fireEvent.change(screen.getByLabelText("Removal deadline (UTC) for member-a"), {
      target: { value: "2099-12-10T18:45" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save deadline" }));
    expect(api.putGrantDeadline).toHaveBeenCalledOnce();

    fireEvent.click(screen.getByRole("button", { name: selected }));
    await waitFor(() => expect(api.fetchGrantDeadlines).toHaveBeenNthCalledWith(2, selected));
    await screen.findByRole("button", { name: "Edit deadline for member-a" });
    vi.mocked(api.fetchGrantDeadlines).mockResolvedValue([permanent, updated, overdue]);
    await act(async () => save.resolve(updated));

    if (selected === "env-a") {
      const cancelled = { ...updated, deadlineRevision: 3, deadlineAt: null, status: "permanent" } as const;
      vi.mocked(api.putGrantDeadline).mockResolvedValueOnce(cancelled);
      vi.mocked(api.fetchGrantDeadlines).mockResolvedValueOnce([permanent, cancelled, overdue]);
      fireEvent.click(screen.getByRole("button", { name: "Cancel deadline for member-a" }));
      expect(api.putGrantDeadline).toHaveBeenLastCalledWith("env-a", updated, null);
      await screen.findByRole("button", { name: "Set deadline for member-a" });
      expect(api.fetchGrantDeadlines).toHaveBeenNthCalledWith(3, "env-a");
    } else {
      expect(api.fetchGrantDeadlines).toHaveBeenCalledTimes(2);
      fireEvent.click(screen.getByRole("button", { name: "Edit deadline for member-a" }));
      expect(screen.getByLabelText("Removal deadline (UTC) for member-a")).toHaveValue("2099-12-01T10:00");
    }
    expect(screen.queryByText("Removal deadline saved.")).not.toBeInTheDocument();
  });

  it("shares the rotated key after an environment is reselected during rotation", async () => {
    const rotation = deferred<void>();
    const oldKey = new Uint8Array([8]);
    const rotatedKey = new Uint8Array([9]);
    vi.mocked(api.postRotate).mockReturnValueOnce(rotation.promise);
    vi.mocked(vault.openEnvGrant).mockImplementation((_master, _keys, grant) => grant);
    vi.mocked(vault.sealGrantTo).mockImplementation((_publicKey, key) => key);
    vi.mocked(api.fetchMyGrant).mockResolvedValue(oldKey);

    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Rotate environment key" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledOnce());

    fireEvent.click(screen.getByRole("button", { name: "env-a" }));
    await screen.findByRole("button", { name: "Rotating…" });
    expect(api.fetchMyGrant).toHaveBeenCalledTimes(2);

    vi.mocked(api.fetchMyGrant).mockResolvedValue(rotatedKey);
    await act(async () => rotation.resolve());
    const recipient = await screen.findByRole("combobox", { name: /Share this environment with/ });
    fireEvent.change(recipient, { target: { value: "member-a" } });
    fireEvent.click(screen.getByRole("button", { name: "Share" }));
    expect(api.createGrant).toHaveBeenCalledExactlyOnceWith("env-a", "member-a", rotatedKey);
    await screen.findByText("shared this environment with member-a");
  });

  it("omits only the confirmed overdue recipient and preserves remaining rotation coverage", async () => {
    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Remove access for member-b" }));
    expect(api.postRotate).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Confirm removal of member-b" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledExactlyOnceWith("env-a", {
      baseRevision: 7,
      grants: [
        { userId: "owner", encVaultKey: new Uint8Array([1]) },
        { userId: "member-a", encVaultKey: new Uint8Array([2]) },
      ],
      dataKeys: [{ secretId: "current", encDataKey: new Uint8Array([8]) }],
      historyKeys: [{ secretId: "current", version: 1, encDataKey: new Uint8Array([8]) }],
      machineGrants: [{ tokenId: "ci", encVaultKey: new Uint8Array([4]) }],
      deadlineRevisions: [
        { userId: "member-b", grantGeneration: 3, deadlineRevision: 2 },
      ],
    }));
    expect(await screen.findByText("Removed access for member-b and rotated the environment key.")).toBeInTheDocument();
  });

  it("retains every holder during ordinary rotation, including overdue grants", async () => {
    await openEnvironment();
    await screen.findByText(/Removal overdue/);
    fireEvent.click(screen.getByRole("button", { name: "Rotate environment key" }));
    await waitFor(() => expect(api.postRotate).toHaveBeenCalledOnce());
    const [, rotation] = vi.mocked(api.postRotate).mock.calls[0];
    expect(rotation.grants.map((grant) => grant.userId)).toEqual(["owner", "member-a", "member-b"]);
    expect(rotation).not.toHaveProperty("deadlineRevisions");
  });

  it("refreshes and stops when the overdue grant changes before rotation", async () => {
    await openEnvironment();
    fireEvent.click(await screen.findByRole("button", { name: "Remove access for member-b" }));
    vi.mocked(api.fetchGrantDeadlines).mockResolvedValue([
      permanent, scheduled, { ...overdue, deadlineRevision: 3, status: "permanent", deadlineAt: null },
    ]);
    fireEvent.click(screen.getByRole("button", { name: "Confirm removal of member-b" }));
    expect(await screen.findByText(/The removal deadline changed/)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText(/Removal overdue/)).toBeNull());
    expect(api.postRotate).not.toHaveBeenCalled();
  });

  it("does not fetch or expose deadline management for an organisation member", async () => {
    vi.mocked(api.fetchOrgs).mockResolvedValue([
      { id: "org-1", encName: new Uint8Array(), role: "member", encOrgKey: null },
    ]);
    await openEnvironment();
    expect(await screen.findByRole("heading", { name: "Secrets" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Environment access deadlines" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Rotate environment key" })).toBeNull();
    expect(api.fetchGrantDeadlines).not.toHaveBeenCalled();
  });
});
