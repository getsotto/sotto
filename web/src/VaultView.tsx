import { useEffect, useRef, useState } from "react";

import {
  createGrant,
  createShare,
  fetchEnvironments,
  fetchEnvironmentProject,
  fetchGrantDeadlines,
  fetchGrantHolders,
  fetchHistory,
  fetchMachineTokens,
  fetchMembers,
  fetchMyGrant,
  fetchOrgs,
  fetchProjects,
  fetchSecrets,
  fetchSnapshot,
  grantOrgKey,
  postRotate,
  putGrantDeadline,
  type Environment,
  type GrantDeadline,
  type Member,
  type Project,
} from "./api";
import { bytesToUrlSafeB64 } from "./base64";
import type { VaultDestination } from "./vaultDestination";
import { GrantDeadlineRow } from "./GrantDeadlineRow";
import { Shell } from "./Shell";
import { TeamPanel } from "./TeamPanel";
import {
  decryptEnvName,
  decryptOrgName,
  decryptProjectName,
  decryptSecretName,
  decryptSecretValue,
  openEnvGrant,
  openOrgKey,
  rewrapDataKey,
  sealForShare,
  sealGrantTo,
  type SecretEntry,
} from "./vault";

interface NamedProject {
  project: Project;
  name: string;
}
interface NamedEnv {
  env: Environment;
  name: string;
}
interface NamedSecret {
  entry: SecretEntry;
  name: string;
}
interface OpenEnv {
  envId: string;
  vaultKey: Uint8Array;
  secrets: NamedSecret[];
}
interface Revealed {
  id: string;
  name: string;
  value: string;
  link: string | null;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

// Fall back to the id if a metadata name can't be decrypted (e.g. an unnamed record).
function nameOr(id: string, decrypt: () => string): string {
  try {
    return decrypt();
  } catch {
    return id;
  }
}

export function VaultView({
  master,
  encPrivateKeys,
  onLogout,
  userId,
  destination,
}: {
  master: Uint8Array;
  encPrivateKeys: Uint8Array;
  onLogout: () => void;
  userId?: string;
  destination?: Extract<VaultDestination, { kind: "environment" }>;
}) {
  const [projects, setProjects] = useState<NamedProject[] | null>(null);
  const [projectsLoading, setProjectsLoading] = useState(true);
  const [projectsError, setProjectsError] = useState<string | null>(null);
  const [projectQuery, setProjectQuery] = useState("");
  const [activeProject, setActiveProject] = useState<NamedProject | null>(null);
  const [envs, setEnvs] = useState<NamedEnv[] | null>(null);
  const [openEnv, setOpenEnv] = useState<OpenEnv | null>(null);
  const [loadingEnvId, setLoadingEnvId] = useState<string | null>(null);
  const [loadingProjectId, setLoadingProjectId] = useState<string | null>(null);
  const [revealed, setRevealed] = useState<Revealed | null>(null);
  const [copyBusy, setCopyBusy] = useState(false);
  const [copyFeedback, setCopyFeedback] = useState<string | null>(null);
  const copyGeneration = useRef(0);
  // Copying straight from a secret row: the value is decrypted for the clipboard only and
  // never rendered. Feedback names the secret, never its value.
  const [rowCopyBusyId, setRowCopyBusyId] = useState<string | null>(null);
  const [rowCopyFeedback, setRowCopyFeedback] = useState<string | null>(null);
  const rowCopyGeneration = useRef(0);
  const [linkCopyBusy, setLinkCopyBusy] = useState(false);
  const [linkCopyFeedback, setLinkCopyFeedback] = useState<string | null>(null);
  const linkCopyGeneration = useRef(0);
  const [secretQuery, setSecretQuery] = useState("");
  const secretSearchInput = useRef<HTMLInputElement>(null);
  // Org members of the active project (loaded when an org env is opened), for the share picker.
  const [members, setMembers] = useState<Member[] | null>(null);
  const [shareTo, setShareTo] = useState("");
  // Opened org keys by org id - org project/env names decrypt under these.
  const [orgKeys, setOrgKeys] = useState<Map<string, Uint8Array>>(new Map());
  const [orgNames, setOrgNames] = useState(new Map<string, string>());
  // The caller's role per org id (rotation is admin/owner-only).
  const [orgRoles, setOrgRoles] = useState<Map<string, string>>(new Map());
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const mutations = useRef(new Set<string>());
  const [mutationByEnv, setMutationByEnv] = useState<Record<string, "sharing" | "rotation" | "deadline">>({});
  const [deadlines, setDeadlines] = useState<GrantDeadline[] | null>(null);
  const [deadlineError, setDeadlineError] = useState<string | null>(null);
  const [deadlineRefresh, setDeadlineRefresh] = useState(0);
  const deadlineLoad = useRef(0);
  const [creatingShare, setCreatingShare] = useState(false);
  const creatingShareRef = useRef(false);
  // Selection loads can resolve out of order; only the latest generation may update the view.
  const projectLoad = useRef(0);
  const envLoad = useRef(0);
  const selectedEnv = useRef<NamedEnv | null>(null);
  const revealGeneration = useRef(0);
  const secretButtons = useRef(new Map<string, HTMLButtonElement>());

  const orgId = activeProject?.project.orgId ?? null;
  const canManageGrants = orgId !== null && ["owner", "admin"].includes(orgRoles.get(orgId) ?? "");
  const openEnvId = openEnv?.envId;
  const mutation = openEnvId === undefined ? undefined : mutationByEnv[openEnvId];

  useEffect(() => {
    if (!canManageGrants || openEnv === null) return;
    const load = ++deadlineLoad.current;
    const selection = envLoad.current;
    const current = () => load === deadlineLoad.current && selection === envLoad.current;
    setDeadlineError(null);
    void fetchGrantDeadlines(openEnv.envId).then(
      (rows) => { if (current()) setDeadlines(rows); },
      (error: unknown) => {
        if (current()) {
          setDeadlines(null);
          setDeadlineError(message(error));
        }
      },
    );
    return () => { ++deadlineLoad.current; };
  }, [canManageGrants, openEnv, deadlineRefresh]);

  function refreshSelectedDeadlines(envId: string) {
    if (selectedEnv.current?.env.id !== envId) return;
    ++deadlineLoad.current;
    setDeadlineRefresh((current) => current + 1);
  }

  function beginMutation(envId: string, operation: "sharing" | "rotation" | "deadline"): boolean {
    if (mutations.current.has(envId)) return false;
    mutations.current.add(envId);
    setMutationByEnv((current) => ({ ...current, [envId]: operation }));
    return true;
  }

  function endMutation(envId: string) {
    mutations.current.delete(envId);
    setMutationByEnv((current) => {
      const next = { ...current };
      delete next[envId];
      return next;
    });
  }

  /// The name-decryption key for a project: its org key when we hold one, else the master key.
  function nameKeyFor(orgId: string | null): Uint8Array {
    return (orgId !== null ? orgKeys.get(orgId) : undefined) ?? master;
  }

  async function loadProjects(keys: Map<string, Uint8Array>) {
    setProjectsLoading(true);
    setProjectsError(null);
    try {
      const [rows, linkedProjectId] = await Promise.all([
        fetchProjects(),
        destination && fetchEnvironmentProject(destination.orgId, destination.envId),
      ]);
      const choices = rows.filter((project) => !destination ||
        (project.id === linkedProjectId && project.orgId === destination.orgId))
        .map((project) => {
          const key = (project.orgId !== null ? keys.get(project.orgId) : undefined) ?? master;
          return {
            project,
            name: nameOr(project.id, () => decryptProjectName(key, project.id, project.encName)),
          };
        }).sort((a, b) => a.name.localeCompare(b.name));
      setProjects(choices);
      if (destination) {
        if (choices.length !== 1) throw new Error("Environment unavailable for this account.");
        await selectProject(choices[0], keys.get(destination.orgId) ?? master);
      }
    } catch (e) {
      setProjects([]);
      setProjectsError(message(e));
    } finally {
      setProjectsLoading(false);
    }
  }

  useEffect(() => {
    let current = true;
    void (async () => {
      // Organisation discovery is optional for personal projects. Keep it isolated so
      // a failure does not prevent the independent project request.
      const keys = new Map<string, Uint8Array>();
      const names = new Map<string, string>();
      const roles = new Map<string, string>();
      try {
        for (const org of await fetchOrgs()) {
          roles.set(org.id, org.role);
          if (org.encOrgKey !== null) {
            try {
              const key = openOrgKey(master, encPrivateKeys, org.encOrgKey);
              keys.set(org.id, key);
              names.set(org.id, nameOr(org.id, () => decryptOrgName(key, org.id, org.encName)));
            } catch {
              // A copy sealed to keys we no longer hold: fall back to master-key naming.
            }
          }
        }
      } catch (e) {
        if (!current) return;
        setError(`organisations unavailable: ${message(e)}`);
      }
      if (!current) return;
      setOrgKeys(keys);
      setOrgNames(names);
      setOrgRoles(roles);

      await loadProjects(keys);
    })();
    return () => { current = false; };
  }, [master, encPrivateKeys, destination]);

  async function selectProject(np: NamedProject, key = nameKeyFor(np.project.orgId)) {
    const load = ++projectLoad.current;
    ++envLoad.current; // a project switch also invalidates any in-flight environment load
    selectedEnv.current = null;
    setLoadingEnvId(null);
    setError(null);
    setNotice(null);
    setActiveProject(np);
    setLoadingProjectId(np.project.id);
    setEnvs(null);
    setOpenEnv(null);
    setRevealed(null);
    setSecretQuery("");
    setMembers(null);
    setDeadlines(null);
    setDeadlineError(null);
    setShareTo(""); // drop a stale member pick so the next env's Share button starts disabled
    try {
      const rows = await fetchEnvironments(np.project.id);
      if (load !== projectLoad.current) {
        return;
      }
      const choices = rows.filter((env) => !destination || env.id === destination.envId)
        .map((env) => ({ env, name: nameOr(env.id, () => decryptEnvName(key, env.id, env.encName)) }))
        .sort((a, b) => a.name.localeCompare(b.name));
      setEnvs(choices);
      if (destination) {
        if (choices.length !== 1) throw new Error("Environment unavailable for this account.");
        await selectEnv(choices[0], np.project.orgId);
      }
    } catch (e) {
      if (load !== projectLoad.current) {
        return;
      }
      setError(message(e));
    } finally {
      if (load === projectLoad.current) {
        setLoadingProjectId(null);
      }
    }
  }

  async function selectEnv(ne: NamedEnv, orgId = activeProject?.project.orgId) {
    const load = ++envLoad.current;
    selectedEnv.current = ne;
    setLoadingEnvId(ne.env.id);
    setError(null);
    setNotice(null);
    setOpenEnv(null);
    setRevealed(null);
    ++rowCopyGeneration.current;
    setRowCopyBusyId(null);
    setRowCopyFeedback(null);
    setSecretQuery("");
    setMembers(null);
    setDeadlines(null);
    setDeadlineError(null);
    setShareTo(""); // the new env reloads its own members; don't carry a stale pick across
    try {
      // Open via our OWN grant, not the env's inline key - on a shared env the inline key is the
      // creator's grant, which our keypair can't open.
      const grant = await fetchMyGrant(ne.env.id);
      if (load !== envLoad.current) {
        return;
      }
      if (grant === null) {
        setError("you have no key for this environment - ask an admin to share it with you");
        setLoadingEnvId(null);
        return;
      }
      const vaultKey = openEnvGrant(master, encPrivateKeys, grant);
      const rows = await fetchSecrets(ne.env.id);
      if (load !== envLoad.current) {
        return;
      }
      const secrets = rows
        .filter((entry) => !entry.deleted)
        .map((entry) => ({
          entry,
          name: nameOr(entry.id, () => decryptSecretName(vaultKey, ne.env.id, entry)),
        }))
        .sort((a, b) => a.name.localeCompare(b.name));
      setOpenEnv({ envId: ne.env.id, vaultKey, secrets });
      setLoadingEnvId(null);
      // Org project: load the member list so the env can be shared from here.
      if (orgId) {
        const rows = await fetchMembers(orgId);
        if (load !== envLoad.current) {
          return;
        }
        setMembers(rows);
      }
    } catch (e) {
      if (load !== envLoad.current) {
        return;
      }
      setError(message(e));
      setLoadingEnvId(null);
    }
  }

  /// Share the open environment with an org member: seal its vault key to their public key.
  async function shareWithMember() {
    if (!canManageGrants || openEnv === null || members === null) {
      return;
    }
    setError(null);
    setNotice(null);
    const member = members.find((m) => m.userId === shareTo);
    if (member === undefined) {
      setError("pick a member to share with");
      return;
    }
    if (member.publicKey === null) {
      setError("that member has no account keys yet - they must finish setup first");
      return;
    }
    const envId = openEnv.envId;
    // Capture the selection generation so a late response cannot paint a notice or error
    // after the user has already switched environment or project.
    const shareEnvLoad = envLoad.current;
    const shareProjectLoad = projectLoad.current;
    const shareStillCurrent = () =>
      shareEnvLoad === envLoad.current && shareProjectLoad === projectLoad.current;
    if (!beginMutation(envId, "sharing")) return;
    try {
      const sealed = sealGrantTo(member.publicKey, openEnv.vaultKey);
      await createGrant(openEnv.envId, member.userId, sealed);
      // Whoever can decrypt the environment should read its display names too: upsert their org-key
      // copy alongside the env grant (best-effort - needs our own copy, and is admin/owner-only
      // server-side). A failure must not undo or mask the env share that already succeeded.
      const orgId = activeProject?.project.orgId ?? null;
      const orgKey = orgId !== null ? orgKeys.get(orgId) : undefined;
      if (orgId !== null && orgKey !== undefined) {
        try {
          await grantOrgKey(orgId, member.userId, sealGrantTo(member.publicKey, orgKey));
        } catch {
          // Best-effort only; the member may just see the org id for names.
        }
      }
      refreshSelectedDeadlines(envId);
      if (shareStillCurrent()) {
        setNotice(`shared this environment with ${member.userId}`);
      }
    } catch (e) {
      if (!shareStillCurrent()) {
        return;
      }
      setError(message(e));
    } finally {
      endMutation(envId);
    }
  }

  async function saveDeadline(grant: GrantDeadline, deadlineAt: string | null) {
    if (!canManageGrants || openEnv === null || !beginMutation(openEnv.envId, "deadline")) return;
    // Keep an older refresh from replacing or clearing the rows during the save.
    ++deadlineLoad.current;
    const { envId } = openEnv;
    const selection = envLoad.current;
    setError(null);
    setNotice(null);
    try {
      const updated = await putGrantDeadline(envId, grant, deadlineAt);
      if (selection === envLoad.current) {
        setDeadlines((rows) => rows?.map((row) => row.userId === updated.userId ? updated : row) ?? null);
        setNotice(deadlineAt === null ? "Removal deadline cancelled." : "Removal deadline saved.");
      }
      refreshSelectedDeadlines(envId);
    } catch (e) {
      if (selection === envLoad.current) {
        setError(message(e));
        setDeadlines(null);
        setDeadlineRefresh((current) => current + 1);
      }
    } finally {
      endMutation(envId);
    }
  }

  /// Rotate the open environment's vault key (admin/owner): rewrap every current + history data
  /// key, re-seal grants for the current holders and machine tokens, then reload under the new key.
  async function rotateEnv(removal?: GrantDeadline) {
    if (!canManageGrants || openEnv === null ||
        (removal !== undefined && removal.userId === userId) ||
        !beginMutation(openEnv.envId, "rotation")) {
      return;
    }
    const envId = openEnv.envId;
    const selectionGeneration = envLoad.current;
    const selectionIsCurrent = () => selectionGeneration === envLoad.current;
    setError(null);
    setNotice(null);
    try {
      // Rotation re-seals a grant for every current holder, so we need the member roster (their
      // public keys). It normally loads when the env opens; fetch it here if it isn't ready yet,
      // instead of silently doing nothing, and surface any failure as an error.
      let roster = members;
      if (roster === null) {
        const orgId = activeProject?.project.orgId;
        if (!orgId) {
          throw new Error("this environment is not in an organisation; nothing to rotate");
        }
        roster = await fetchMembers(orgId);
        if (selectionIsCurrent()) {
          setMembers(roster);
        }
      }
      const newKey = crypto.getRandomValues(new Uint8Array(32));
      const snap = await fetchSnapshot(openEnv.envId);
      const dataKeys = snap.secrets.map((s) => ({
        secretId: s.id,
        encDataKey: rewrapDataKey(openEnv.vaultKey, newKey, openEnv.envId, s.id, s.version, s.encDataKey),
      }));
      const historyKeys = (await fetchHistory(openEnv.envId)).map((h) => ({
        secretId: h.secretId,
        version: h.version,
        encDataKey: rewrapDataKey(openEnv.vaultKey, newKey, openEnv.envId, h.secretId, h.version, h.encDataKey),
      }));
      const currentDeadlines = removal === undefined ? null : await fetchGrantDeadlines(envId);
      const currentRemoval = currentDeadlines?.find((grant) => grant.userId === removal?.userId);
      if (removal !== undefined && (
        currentRemoval === undefined ||
        currentRemoval.grantGeneration !== removal.grantGeneration ||
        currentRemoval.deadlineRevision !== removal.deadlineRevision ||
        currentRemoval.deadlineRevision === null ||
        currentRemoval.deadlineAt === null ||
        currentRemoval.status !== "overdue"
      )) {
        throw new Error("The removal deadline changed or is unavailable. Check the current grant before trying again.");
      }
      const holders = currentDeadlines === null
        ? await fetchGrantHolders(envId)
        : currentDeadlines.map((grant) => grant.userId);
      const deadlineRevisions = currentRemoval?.deadlineRevision == null ? undefined : [{
        userId: currentRemoval.userId,
        grantGeneration: currentRemoval.grantGeneration,
        deadlineRevision: currentRemoval.deadlineRevision,
      }];
      const grants: { userId: string; encVaultKey: Uint8Array }[] = [];
      for (const holder of holders) {
        if (holder === removal?.userId) continue;
        const m = roster.find((mm) => mm.userId === holder);
        if (m === undefined || m.publicKey === null) {
          throw new Error(`cannot re-grant ${holder}: no public key on file`);
        }
        grants.push({ userId: holder, encVaultKey: sealGrantTo(m.publicKey, newKey) });
      }
      const machineGrants = (await fetchMachineTokens(openEnv.envId)).map((t) => ({
        tokenId: t.tokenId,
        encVaultKey: sealGrantTo(t.publicKey, newKey),
      }));
      await postRotate(openEnv.envId, {
        baseRevision: snap.revision,
        grants,
        dataKeys,
        machineGrants,
        historyKeys,
        ...(deadlineRevisions === undefined ? {} : { deadlineRevisions }),
      });
      const current = selectedEnv.current;
      if (current?.env.id === envId) {
        // The same environment may have been reopened with the old grant while rotation ran.
        const reloadGeneration = envLoad.current + 1;
        await selectEnv(current);
        if (envLoad.current === reloadGeneration) {
          setNotice(removal === undefined ? "environment key rotated" : `Removed access for ${removal.userId} and rotated the environment key.`);
        }
      }
    } catch (e) {
      if (selectionIsCurrent()) {
        setError(message(e));
        setDeadlineRefresh((current) => current + 1);
      }
    } finally {
      endMutation(envId);
    }
  }

  function reveal(ns: NamedSecret) {
    if (openEnv === null) {
      return;
    }
    ++copyGeneration.current;
    setCopyBusy(false);
    setCopyFeedback(null);
    ++linkCopyGeneration.current;
    setLinkCopyBusy(false);
    setLinkCopyFeedback(null);
    setError(null);
    try {
      const value = decryptSecretValue(openEnv.vaultKey, openEnv.envId, ns.entry);
      ++revealGeneration.current;
      setRevealed({ id: ns.entry.id, name: ns.name, value, link: null });
    } catch (e) {
      setError(message(e));
    }
  }

  async function copySecretFromRow(ns: NamedSecret) {
    if (openEnv === null || rowCopyBusyId !== null) return;
    const generation = ++rowCopyGeneration.current;
    setRowCopyBusyId(ns.entry.id);
    setRowCopyFeedback(null);
    try {
      if (navigator.clipboard?.writeText === undefined) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(
        decryptSecretValue(openEnv.vaultKey, openEnv.envId, ns.entry),
      );
      if (generation === rowCopyGeneration.current) setRowCopyFeedback(`Copied ${ns.name}.`);
    } catch {
      if (generation === rowCopyGeneration.current) {
        setRowCopyFeedback(
          `Could not copy ${ns.name}. Try again, or open it to reveal and copy the value yourself.`,
        );
      }
    } finally {
      if (generation === rowCopyGeneration.current) setRowCopyBusyId(null);
    }
  }

  async function copySecret(current: Revealed) {
    if (copyBusy) return;
    const generation = ++copyGeneration.current;
    setCopyBusy(true);
    setCopyFeedback(null);
    try {
      if (navigator.clipboard?.writeText === undefined) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(current.value);
      if (generation === copyGeneration.current) setCopyFeedback("Secret copied.");
    } catch {
      if (generation === copyGeneration.current) {
        setCopyFeedback("Copy failed. Select the value above and copy it manually.");
      }
    } finally {
      if (generation === copyGeneration.current) setCopyBusy(false);
    }
  }

  async function copyShareLink(current: Revealed) {
    if (current.link === null || linkCopyBusy) {
      return;
    }
    const generation = ++linkCopyGeneration.current;
    setLinkCopyBusy(true);
    setLinkCopyFeedback(null);
    try {
      if (navigator.clipboard?.writeText === undefined) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(current.link);
      if (generation === linkCopyGeneration.current) {
        setLinkCopyFeedback("Share link copied.");
      }
    } catch {
      if (generation === linkCopyGeneration.current) {
        setLinkCopyFeedback(
          "Copy failed. Select the share link above and copy it manually.",
        );
      }
    } finally {
      if (generation === linkCopyGeneration.current) {
        setLinkCopyBusy(false);
      }
    }
  }

  async function share(current: Revealed) {
    if (creatingShareRef.current) {
      return;
    }
    creatingShareRef.current = true;
    setCreatingShare(true);
    setError(null);
    const generation = revealGeneration.current;
    try {
      const { encBlob, fragmentKey } = sealForShare(current.value);
      const token = await createShare(encBlob, 1);
      if (generation !== revealGeneration.current) {
        return;
      }
      const link = `${window.location.origin}/s/${token}#${bytesToUrlSafeB64(fragmentKey)}`;
      setRevealed({ ...current, link });
    } catch (e) {
      if (generation === revealGeneration.current) {
        setError(message(e));
      }
    } finally {
      creatingShareRef.current = false;
      setCreatingShare(false);
    }
  }

  const normalizedProjectQuery = projectQuery.trim().toLocaleLowerCase();
  const filteredProjects = (projects ?? []).filter((project) =>
    project.name.toLocaleLowerCase().includes(normalizedProjectQuery),
  );
  const normalizedSecretQuery = secretQuery.trim().toLocaleLowerCase();
  const filteredSecrets =
    openEnv?.secrets.filter((secret) =>
      secret.name.toLocaleLowerCase().includes(normalizedSecretQuery),
    ) ?? [];
  const secretSearchStatus =
    normalizedSecretQuery === ""
      ? `${filteredSecrets.length} secret ${filteredSecrets.length === 1 ? "name" : "names"} available.`
      : filteredSecrets.length === 0
        ? "No secret names match this search."
        : `${filteredSecrets.length} secret ${filteredSecrets.length === 1 ? "name matches" : "names match"} this search.`;

  function hideRevealed() {
    if (revealed === null) {
      return;
    }
    const id = revealed.id;
    ++revealGeneration.current;
    ++linkCopyGeneration.current;
    setLinkCopyBusy(false);
    setLinkCopyFeedback(null);
    setRevealed(null);
    secretButtons.current.get(id)?.focus();
  }

  return (
    <Shell onLogout={onLogout}>
      <h1>Your vault</h1>
      <p className="muted">
        Everything you can decrypt on this device. Names are metadata; values stay sealed until you
        reveal them.
      </p>
      <p><a href="/cloud">Manage Cloud billing and recovery</a></p>
      {error !== null && <p role="alert">{error}</p>}
      <div role="status" aria-live="polite" aria-atomic="true">
        {notice !== null && <p className="notice">{notice}</p>}
      </div>

      {destination ? (
        <section>
          <h2>Requested environment</h2>
          {projectsError !== null && (
            <p>
              <span role="alert">{projectsError}</span>{" "}
              <button onClick={() => void loadProjects(orgKeys)}>Retry</button>
            </p>
          )}
          {projectsLoading && <p className="muted">Loading…</p>}
          {activeProject && envs?.[0] && <p>{activeProject.name} / {envs[0].name}</p>}
          <a href="/app">Back to vault</a>
        </section>
      ) : <section>
        <h2>Projects</h2>
        {projectsLoading ? (
          <p className="muted">Loading…</p>
        ) : (projects ?? []).length === 0 && projectsError === null ? (
          <p className="muted">
            No synced projects are available for this account. If you already have a local Sotto
            project, run <code>sotto login</code> for this account and <code>sotto push</code> from
            that project.
          </p>
        ) : (
          <>
            {projectsError !== null && (
              <p>
                <span role="alert">{projectsError}</span>{" "}
                <button onClick={() => void loadProjects(orgKeys)}>Retry projects</button>
              </p>
            )}
{(projects ?? []).length > 0 && (
              <>
                <label>
                  Filter projects by name
                  <input
                    type="search"
                    value={projectQuery}
                    onChange={(event) => setProjectQuery(event.target.value)}
                    autoComplete="off"
                  />
                </label>
                {filteredProjects.length === 0 ? (
                  <p className="muted" role="status">No projects match this filter.</p>
                ) : (
                  <ul className="items">
                    {filteredProjects.map((p) => (
                      <li key={p.project.id}>
                        <button
                          onClick={() => void selectProject(p)}
                          aria-current={activeProject?.project.id === p.project.id ? "true" : undefined}
                          aria-busy={loadingProjectId === p.project.id ? "true" : undefined}
                        >
                          {p.name}
                          <span className="meta">{p.project.orgId === null
                            ? "personal"
                            : orgNames.get(p.project.orgId) || p.project.orgId}</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </>
            )}
          </>
        )}
      </section>}

      {!destination && envs !== null && (
        <section>
          <h2>Environments</h2>
          {envs.length === 0 ? (
            <p className="muted">No environments are available in this project.</p>
          ) : (
            <ul className="items">
              {envs.map((e) => (
                <li key={e.env.id}>
                  <button
                    onClick={() => void selectEnv(e)}
                    aria-current={openEnv?.envId === e.env.id ? "true" : undefined}
                    aria-busy={loadingEnvId === e.env.id ? "true" : undefined}
                  >
                    {e.name}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}

      {!destination && loadingProjectId !== null && (
        <section aria-busy="true">
          <h2>Environments</h2>
          <p role="status" aria-live="polite" className="muted">Loading environments…</p>
        </section>
      )}

      {loadingEnvId !== null && (
        <p role="status" aria-live="polite" className="muted">
          Opening environment…
        </p>
      )}

      {openEnv !== null && (
        <section>
          <h2>Secrets</h2>
          {openEnv.secrets.length === 0 ? (
            <p className="muted">No secrets in this environment.</p>
          ) : (
            <>
              <label>
                Search secret names
                <input
                  ref={secretSearchInput}
                  type="search"
                  value={secretQuery}
                  onChange={(e) => setSecretQuery(e.target.value)}
                  autoComplete="off"
                />
              </label>
              {secretQuery !== "" && (
                <button
                  type="button"
                  onClick={() => {
                    setSecretQuery("");
                    secretSearchInput.current?.focus();
                  }}
                >
                  Clear search
                </button>
              )}
              <p
                className="muted"
                role="status"
                aria-live="polite"
                aria-atomic="true"
                aria-label="Secret search results"
              >
                {secretSearchStatus}
              </p>
              {filteredSecrets.length > 0 && (
                <ul className="items">
              {filteredSecrets.map((s) => (
                <li key={s.entry.id} className="secret-row">
                  <button
                    ref={(node) => {
                      if (node === null) {
                        secretButtons.current.delete(s.entry.id);
                      } else {
                        secretButtons.current.set(s.entry.id, node);
                      }
                    }}
                    onClick={() => reveal(s)}
                    aria-current={revealed?.id === s.entry.id ? "true" : undefined}
                  >
                    {s.name}
                  </button>
                  <button
                    className="row-copy"
                    aria-label={`Copy ${s.name}`}
                    // aria-disabled, not disabled: a disabled button loses
                    // focus while the copy is pending. copySecretFromRow
                    // ignores clicks while one is busy.
                    aria-disabled={rowCopyBusyId !== null || undefined}
                    onClick={() => void copySecretFromRow(s)}
                  >
                    {rowCopyBusyId === s.entry.id ? "Copying…" : "Copy"}
                  </button>
                </li>
              ))}
                </ul>
              )}
              {/* Mounted empty, so the result is announced as a change. */}
              <p role="status" className="row-copy-status">{rowCopyFeedback ?? ""}</p>
            </>
          )}
          {members !== null && members.length > 0 && canManageGrants && (
            <form
              className="row"
              onSubmit={(e) => {
                e.preventDefault();
                void shareWithMember();
              }}
            >
              <label>
                Share this environment with
                <select
                  value={shareTo}
                  onChange={(e) => setShareTo(e.target.value)}
                  disabled={mutation !== undefined}
                >
                  <option value="">- pick a member -</option>
                  {members.map((m) => (
                    <option key={m.userId} value={m.userId}>
                      {m.userId} ({m.role})
                    </option>
                  ))}
                </select>
              </label>
              <button
                type="submit"
                disabled={shareTo === "" || mutation !== undefined}
              >
                {mutation === "sharing" ? "Sharing…" : "Share"}
              </button>
            </form>
          )}
          {canManageGrants && (
            <>
              {(deadlines !== null || deadlineError !== null) && (
                <section aria-label="Environment access deadlines">
                  <h3>Environment access deadlines</h3>
                  {deadlineError !== null && <p role="alert">{deadlineError}</p>}
                  {deadlines !== null && (
                    <>
                      <p className="muted">Access continues until an admin or owner removes the grant by rotating the environment key.</p>
                      <ul>
                        {deadlines.map((grant) => (
                          <GrantDeadlineRow
                            key={JSON.stringify([grant.userId, grant.grantGeneration, grant.deadlineRevision, grant.deadlineAt])}
                            grant={grant}
                            busy={mutation !== undefined}
                            canRemove={grant.userId !== userId}
                            onSave={(deadlineAt) => void saveDeadline(grant, deadlineAt)}
                            onRemove={() => void rotateEnv(grant)}
                          />
                        ))}
                      </ul>
                    </>
                  )}
                  <button type="button" disabled={mutation !== undefined}
                    onClick={() => setDeadlineRefresh((current) => current + 1)}>
                    Refresh deadlines
                  </button>
                </section>
              )}
              <p>
                <button
                  type="button"
                  onClick={() => void rotateEnv()}
                  disabled={mutation !== undefined}
                >
                  {mutation === "rotation" ? "Rotating…" : "Rotate environment key"}
                </button>
              </p>
            </>
          )}
        </section>
      )}

      {revealed !== null && (
        <section
          onKeyDown={(event) => {
            if (event.key !== "Escape") {
              return;
            }
            event.preventDefault();
            hideRevealed();
          }}
        >
          <h2 id="vault-secret-heading">{revealed.name}</h2>
          <textarea
            aria-labelledby="vault-secret-heading"
            className="secret-value"
            readOnly
            value={revealed.value}
            rows={3}
            spellCheck={false}
          />
          <button disabled={copyBusy} onClick={() => void copySecret(revealed)}>
            {copyBusy ? "Copying…" : "Copy secret"}
          </button>
          {copyFeedback !== null && <p role="status">{copyFeedback}</p>}
          <button className="ghost" onClick={hideRevealed}>
            Hide secret
          </button>
          <p className="muted">Press Escape to hide this secret.</p>
          {revealed.link === null ? (
            <button
              className="ghost"
              onClick={() => void share(revealed)}
              disabled={creatingShare}
            >
              {creatingShare ? "Creating…" : "Create one-time share link"}
            </button>
          ) : (
            <>
              <p id="vault-share-link-label" className="muted">
                Share link (burns after one view):
              </p>
              <textarea
                aria-labelledby="vault-share-link-label"
                className="share-link"
                readOnly
                value={revealed.link}
                rows={2}
                spellCheck={false}
              />
              <button
                disabled={linkCopyBusy}
                onClick={() => void copyShareLink(revealed)}
              >
                {linkCopyBusy ? "Copying…" : "Copy share link"}
              </button>
              {linkCopyFeedback !== null && (
                <p role="status">{linkCopyFeedback}</p>
              )}
            </>
          )}
        </section>
      )}

      {!destination && <TeamPanel master={master} encPrivateKeys={encPrivateKeys} />}
    </Shell>
  );
}
