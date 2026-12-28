import { useEffect, useRef, useState } from "react";

import {
  createCheckout,
  createPortal,
  fetchAudit,
  fetchEntitlements,
  fetchMembers,
  fetchOrgs,
  fetchSponsoredSeats,
  fetchSponsoredQuote,
  createSponsoredCheckout,
  grantOrgKey,
  inviteMember,
  promoteMember,
  type AuditEvent,
  type BillingOffer,
  type Entitlements,
  type Member,
  type Org,
  type SponsoredQuote,
} from "./api";
import { decryptOrgName, openOrgKey, sealGrantTo } from "./vault";
import { AccessConnectionPanel, AccessPilotEntry } from "./AccessConnectionPanel";
import { AgentPolicyPanel } from "./AgentPolicyPanel";
import { OrganisationDeletionPanel } from "./OrganisationDeletionPanel";
import { SponsoredTransferStart } from "./PayerTransferStart";

interface NamedOrg {
  org: Org;
  name: string;
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/// The `?billing=success|cancelled` parameter Stripe Checkout returns with. Pure - StrictMode
/// double-invokes state initialisers in development, so consuming the parameter here would eat
/// it before the surviving render; the URL cleanup lives in an effect instead.
function parseBillingOutcome(): "success" | "cancelled" | null {
  const outcome = new URLSearchParams(window.location.search).get("billing");
  return outcome === "success" || outcome === "cancelled" ? outcome : null;
}

/// Remove the consumed `billing` parameter so a reload doesn't repeat the banner, preserving any
/// other query parameters and the fragment. Idempotent - safe under StrictMode's double effects.
function clearBillingParam() {
  const params = new URLSearchParams(window.location.search);
  if (!params.has("billing")) {
    return;
  }
  params.delete("billing");
  const query = params.toString();
  window.history.replaceState(
    null,
    "",
    window.location.pathname + (query !== "" ? `?${query}` : "") + window.location.hash,
  );
}

/// Best-effort org-name decryption via the caller's sealed org-key copy; the org id otherwise.
function orgDisplayName(master: Uint8Array, encPrivateKeys: Uint8Array, org: Org): string {
  if (org.encOrgKey === null) {
    return org.id; // not granted the org key (yet): show the id
  }
  try {
    const key = openOrgKey(master, encPrivateKeys, org.encOrgKey);
    return decryptOrgName(key, org.id, org.encName);
  } catch {
    return org.id; // a pre-org-key name, or a copy sealed to keys we no longer hold
  }
}

function PromoteMember({ orgId, userId, onPromoted }: {
  orgId: string;
  userId: string;
  onPromoted: () => void;
}) {
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function promote() {
    setBusy(true);
    setError(null);
    try {
      await promoteMember(orgId, userId);
      onPromoted();
    } catch (e) {
      setError(message(e));
      setBusy(false);
    }
  }

  if (!confirming) {
    return <button onClick={() => setConfirming(true)}>Make admin</button>;
  }
  return (
    <div>
      <p>This lets {userId} manage organisation members and review access requests.</p>
      <button disabled={busy} onClick={() => void promote()}>Confirm promotion</button>{" "}
      <button disabled={busy} onClick={() => { setConfirming(false); setError(null); }}>Cancel</button>
      {error !== null && <p role="alert">{error}</p>}
    </div>
  );
}

/// The team section: the caller's organisations, each expandable to its member list, with
/// invite-by-email for admins/owners. Org names decrypt through the org key every member holds;
/// an ungranted member sees the org id. Inviting also seals the org key to the invitee.
export function TeamPanel({
  master,
  encPrivateKeys,
  linkedOrgId,
}: {
  master: Uint8Array;
  encPrivateKeys: Uint8Array;
  linkedOrgId?: string;
}) {
  const [orgs, setOrgs] = useState<NamedOrg[] | null>(null);
  const [orgsLoading, setOrgsLoading] = useState(true);
  const [orgsError, setOrgsError] = useState<string | null>(null);
  const [openOrg, setOpenOrg] = useState<NamedOrg | null>(null);
  const [members, setMembers] = useState<Member[] | null>(null);
  const [managersOnly, setManagersOnly] = useState(false);
  const [membersLoading, setMembersLoading] = useState(false);
  const [audit, setAudit] = useState<AuditEvent[] | null>(null);
  // The limit used for the audit response currently on screen.
  const [auditLimit, setAuditLimit] = useState(50);
  const [auditLoading, setAuditLoading] = useState(false);
  const [auditError, setAuditError] = useState<string | null>(null);
  const [plan, setPlan] = useState<Entitlements | null>(null);
  const [email, setEmail] = useState("");
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [billingBusy, setBillingBusy] = useState(false);
  const [inviteBusy, setInviteBusy] = useState(false);
  const [billingOutcome] = useState(parseBillingOutcome);
  const [deletionActive, setDeletionActive] = useState(false);
  const [sponsoredSeats, setSponsoredSeats] = useState<import("./api").SponsoredSeat[]>([]);
  const [sponsoredAvailable, setSponsoredAvailable] = useState<boolean | null>(null);
  const [sponsoredBeneficiary, setSponsoredBeneficiary] = useState("");
  const [sponsoredAction, setSponsoredAction] = useState<"add" | "remove" | "replace">("add");
  const [sponsoredReplacement, setSponsoredReplacement] = useState("");
  const [sponsoredUntil, setSponsoredUntil] = useState("");
  const [sponsoredBusy, setSponsoredBusy] = useState(false);
  const [sponsoredQuote, setSponsoredQuote] = useState<SponsoredQuote | null>(null);
  const sponsoredAttempt = useRef<{
    fingerprint: string;
    effectiveFrom: number;
    idempotencyKey: string;
  } | null>(null);
  const orgLoadGeneration = useRef(0);
  const billingGeneration = useRef(0);
  const inviteInFlight = useRef(false);
  const auditInFlight = useRef(false);

  useEffect(() => {
    if (billingOutcome !== null) {
      clearBillingParam();
    }
  }, [billingOutcome]);

  async function loadOrgs() {
    setOrgsLoading(true);
    setOrgsError(null);
    try {
      const rows = await fetchOrgs();
      const choices = rows.filter((org) => linkedOrgId === undefined || org.id === linkedOrgId)
        .map((org) => ({ org, name: orgDisplayName(master, encPrivateKeys, org) }))
        .sort((a, b) => a.name.localeCompare(b.name));
      setOrgs(choices);
      if (linkedOrgId !== undefined && choices.length === 1) await selectOrg(choices[0]);
    } catch (e) {
      setOrgsError(message(e));
    } finally {
      setOrgsLoading(false);
    }
  }

  useEffect(() => {
    void loadOrgs();
  }, [master, encPrivateKeys, linkedOrgId]);

  // `limit` is undefined for the first page, which keeps the API's default of 50.
  async function loadAudit(orgId: string, generation: number, limit?: number) {
    const isCurrent = () => generation === orgLoadGeneration.current;
    if (!isCurrent() || auditInFlight.current) return;
    auditInFlight.current = true;
    setAuditLoading(true);
    setAuditError(null);
    try {
      const nextAudit = limit === undefined ? await fetchAudit(orgId) : await fetchAudit(orgId, limit);
      if (isCurrent()) {
        setAudit(nextAudit);
        setAuditLimit(limit ?? 50);
      }
    } catch (e) {
      if (isCurrent()) setAuditError(message(e));
    } finally {
      if (isCurrent()) {
        auditInFlight.current = false;
        setAuditLoading(false);
      }
    }
  }

  async function selectOrg(no: NamedOrg) {
    const generation = ++orgLoadGeneration.current;
    const isCurrent = () => generation === orgLoadGeneration.current;
    ++billingGeneration.current;
    setBillingBusy(false);
    setSponsoredBusy(false);
    setSponsoredQuote(null);
    setError(null);
    setNotice(null);
    setOpenOrg(no);
    setMembers(null);
    setManagersOnly(false);
    setMembersLoading(true);
    setAudit(null);
    setAuditLimit(50);
    setAuditLoading(false);
    setAuditError(null);
    auditInFlight.current = false;
    setPlan(null);
    setDeletionActive(false);
    setSponsoredSeats([]);
    setSponsoredAvailable(null);
    setSponsoredQuote(null);
    try {
      const nextMembers = await fetchMembers(no.org.id);
      if (!isCurrent()) return;
      setMembers(nextMembers);
      setMembersLoading(false);
      if (linkedOrgId !== undefined) return;
      const entitlements = await fetchEntitlements(no.org.id);
      if (!isCurrent()) return;
      setPlan(entitlements);
      const auditAllowed =
        ["owner", "admin"].includes(no.org.role) &&
        entitlements.effectiveTier === "team";
      setAuditLoading(auditAllowed);
      if (["owner", "admin"].includes(no.org.role)) {
        // Sponsored billing is opt-in and may be absent on older servers. It must not hide the
        // established membership surface when that capability is unavailable.
        try {
          const nextSeats = await fetchSponsoredSeats(no.org.id);
          if (!isCurrent()) return;
          setSponsoredSeats(nextSeats);
          setSponsoredAvailable(true);
        } catch {
          if (!isCurrent()) return;
          setSponsoredSeats([]);
          setSponsoredAvailable(false);
        }
      }
      // The audit log is admin/owner-only AND a Team feature; skip the fetch when gated.
      if (auditAllowed) {
        await loadAudit(no.org.id, generation);
      }
    } catch (e) {
      if (isCurrent()) {
        setError(message(e));
        setMembersLoading(false);
      }
    }
  }

  async function addSponsoredSeat() {
    if (openOrg === null || sponsoredBeneficiary.trim() === "") return;
    const orgId = openOrg.org.id;
    const generation = orgLoadGeneration.current;
    const isCurrent = () => generation === orgLoadGeneration.current;
    setSponsoredBusy(true);
    setError(null);
    try {
      const beneficiaryId = sponsoredBeneficiary.trim();
      if (sponsoredQuote === null) {
        const offer: BillingOffer = "standard_monthly";
        const quotedBeneficiaryId = sponsoredAction === "replace" ? sponsoredReplacement.trim() : beneficiaryId;
        const quote = await fetchSponsoredQuote(orgId, {
          action: sponsoredAction,
          offer,
          beneficiaryIds: [quotedBeneficiaryId],
        });
        if (!isCurrent()) return;
        sponsoredAttempt.current = null;
        setSponsoredQuote(quote);
        return;
      }
      const quote = sponsoredQuote;
      const effectiveUntil = sponsoredUntil === "" ? undefined : Math.floor(new Date(`${sponsoredUntil}T23:59:59Z`).getTime() / 1000);
      const fingerprint = JSON.stringify([
        orgId,
        sponsoredAction,
        beneficiaryId,
        sponsoredAction === "replace" ? sponsoredReplacement.trim() : null,
        quote.offer,
        quote.quoteVersion,
        quote.quoteExpiresAtEpoch,
        effectiveUntil ?? null,
      ]);
      if (sponsoredAttempt.current?.fingerprint !== fingerprint) {
        sponsoredAttempt.current = {
          fingerprint,
          effectiveFrom: Math.min(Math.floor(Date.now() / 1000) + 30, quote.quoteExpiresAtEpoch - 1),
          idempotencyKey: crypto.randomUUID(),
        };
      }
      const attempt = sponsoredAttempt.current;
      const result = await createSponsoredCheckout(orgId, {
        action: sponsoredAction,
        offer: quote.offer,
        beneficiaryId,
        replacementBeneficiaryId: sponsoredAction === "replace" ? sponsoredReplacement.trim() : undefined,
        quoteVersion: quote.quoteVersion,
        quoteExpiresAtEpoch: quote.quoteExpiresAtEpoch,
        effectiveFrom: attempt.effectiveFrom,
        effectiveUntil,
        idempotencyKey: attempt.idempotencyKey,
        returnUrl: window.location.origin,
      });
      if (!isCurrent()) return;
      sponsoredAttempt.current = null;
      if (result.state === "failed") {
        setSponsoredQuote(null);
        setError("The previous seat change expired or was rejected. Review a fresh quote to try again.");
        return;
      }
      if (result.checkoutUrl !== null) window.location.assign(result.checkoutUrl);
      else setNotice("Seat checkout is pending provider confirmation. Reload shortly.");
    } catch (e) {
      if (!isCurrent()) return;
      // A conflict means this price or quote can no longer be honoured. Force a fresh server
      // quote before another checkout attempt instead of resubmitting the stale one.
      if (e instanceof Error && e.message.includes("(409)")) {
        sponsoredAttempt.current = null;
        setSponsoredQuote(null);
      }
      setError(message(e));
    } finally {
      if (isCurrent()) setSponsoredBusy(false);
    }
  }

  async function invite(no: NamedOrg) {
    if (inviteInFlight.current) return;
    const submittedEmail = email.trim();
    if (submittedEmail === "") return;
    const generation = orgLoadGeneration.current;
    const isCurrent = () => generation === orgLoadGeneration.current;
    setError(null);
    setNotice(null);
    inviteInFlight.current = true;
    setInviteBusy(true);
    try {
      const invited = await inviteMember(no.org.id, submittedEmail);
      // Grant the invitee the org key so display names decrypt for them (best-effort: needs their
      // public key on file and our own org-key copy). A failure here - e.g. our copy is sealed to an
      // old keypair after a reset, or the server rejects the grant - must not fail the invite, which
      // has already succeeded; the invitee just sees the org id until someone re-grants the key.
      if (invited.publicKey !== null && no.org.encOrgKey !== null) {
        try {
          const orgKey = openOrgKey(master, encPrivateKeys, no.org.encOrgKey);
          await grantOrgKey(no.org.id, invited.userId, sealGrantTo(invited.publicKey, orgKey));
        } catch {
          // Best-effort only.
        }
      }
      if (!isCurrent()) return;
      setNotice(`invited ${submittedEmail} (${invited.userId})`);
      setEmail("");
      const nextMembers = await fetchMembers(no.org.id);
      if (isCurrent()) setMembers(nextMembers);
    } catch (e) {
      if (isCurrent()) setError(message(e));
    } finally {
      inviteInFlight.current = false;
      setInviteBusy(false);
    }
  }

  /// Hand the browser to a Stripe-hosted page. `busy` stays set on success: the page is about to
  /// navigate away, and re-enabling would invite a double click while it does.
  async function goToStripe(fetchUrl: (orgId: string) => Promise<string>, orgId: string) {
    const generation = ++billingGeneration.current;
    const isCurrent = () => generation === billingGeneration.current;
    setError(null);
    setNotice(null);
    setBillingBusy(true);
    try {
      const url = await fetchUrl(orgId);
      if (!isCurrent()) return;
      window.location.assign(url);
    } catch (e) {
      if (!isCurrent()) return;
      setError(message(e));
      setBillingBusy(false);
    }
  }

  // A known-empty org list means no team section. While still loading, or after a load error, keep
  // rendering so the error (or a loading state) stays visible instead of the panel vanishing.
  if (orgs !== null && orgs.length === 0) {
    return linkedOrgId ? <p role="alert">Organisation unavailable for this account.</p> : null;
  }
  // Admin/owner: the server's bar for both membership management and billing.
  const canManage =
    openOrg !== null && ["owner", "admin"].includes(openOrg.org.role) && !deletionActive;

  const visibleMembers = managersOnly
    ? members?.filter((member) => member.role === "owner" || member.role === "admin") ?? null
    : members;
  const membersGeneration = orgLoadGeneration.current;
  // The API only takes a limit (max 500), so loading more re-requests a larger window.
  const nextAuditLimit = audit === null ? undefined : Math.min(500, audit.length + 50);
  const auditHasMore = audit !== null && audit.length === auditLimit && auditLimit < 500;

  return (
    <section>
      {linkedOrgId === undefined && <h2>Organisations</h2>}
      {billingOutcome === "success" && (
        <p className="notice">
          Payment received. Your Team plan activates as soon as Stripe confirms, usually within
          seconds.
        </p>
      )}
      {billingOutcome === "cancelled" && (
        <p className="muted">Checkout cancelled. Nothing was charged.</p>
      )}
      {error !== null && <p role="alert">{error}</p>}
      {orgsError !== null && (
        <p>
          <span role="alert">{orgsError}</span>{" "}
          <button disabled={orgsLoading} onClick={() => void loadOrgs()}>
            {orgsLoading ? "Retrying…" : "Retry organisations"}
          </button>
        </p>
      )}
      <div role="status" aria-live="polite" aria-atomic="true">
        {notice !== null && <p className="notice">{notice}</p>}
      </div>
      {orgsLoading && orgs === null && <p className="muted">Loading…</p>}
      {linkedOrgId === undefined && orgs !== null && (
        <ul className="items">
          {orgs.map((o) => (
            <li key={o.org.id}>
              <button
                onClick={() => void selectOrg(o)}
                aria-current={openOrg?.org.id === o.org.id ? "true" : undefined}
              >
                {o.name}
                <span className="meta">{o.org.role}</span>
              </button>
            </li>
          ))}
        </ul>
      )}

      {openOrg !== null && (
        <>
          <p>Organisation ID: <code>{openOrg.org.id}</code></p>
          {plan !== null && (
            <p>
              Plan: <strong>{plan.effectiveTier}</strong>
              {plan.tier !== plan.effectiveTier && plan.trialEndsAt !== null
                ? ` (trial ends ${plan.trialEndsAt})`
                : ""}
              {plan.limits !== null
                ? ` - up to ${plan.limits.maxMembers} members, ${plan.limits.maxOrgProjects} project(s)`
                : ""}
            </p>
          )}
          {plan !== null &&
            canManage &&
            plan.billingEnabled &&
            (plan.tier === "team" || plan.purchasesEnabled) && (
            <p>
              {plan.tier !== "team" ? (
                <button
                  className="primary"
                  disabled={billingBusy}
                  onClick={() => void goToStripe(createCheckout, openOrg.org.id)}
                >
                  {billingBusy ? "Opening checkout…" : "Upgrade to Team"}
                </button>
              ) : (
                <button
                  disabled={billingBusy}
                  onClick={() => void goToStripe(createPortal, openOrg.org.id)}
                >
                  {billingBusy ? "Opening portal…" : "Manage billing"}
                </button>
              )}
            </p>
          )}
          {/* Deletion status is owner-only; admins keep this read surface, while the server rejects
              their organisation writes with 409 during an active deletion. */}
          {openOrg.org.role === "owner" && (
            <OrganisationDeletionPanel
              orgId={openOrg.org.id}
              orgName={openOrg.name}
              onActiveChange={setDeletionActive}
            />
          )}
          {linkedOrgId === undefined && (openOrg.org.role === "owner"
            ? <AccessConnectionPanel key={openOrg.org.id} orgId={openOrg.org.id} deleting={deletionActive} />
            : <AccessPilotEntry key={openOrg.org.id} orgId={openOrg.org.id} />)}
          {(!linkedOrgId || linkedOrgId === openOrg.org.id) && (
            <AgentPolicyPanel key={`agent-policy-${openOrg.org.id}`} orgId={openOrg.org.id} canManage={canManage} />
          )}
          <h3>Members of {openOrg.name}</h3>
          {membersLoading && (
            <p className="muted">Loading…</p>
          )}
          {visibleMembers !== null && (
            <label className="check-label">
              <input
                type="checkbox"
                checked={managersOnly}
                onChange={(event) => setManagersOnly(event.target.checked)}
              />
              Show only owners and admins
            </label>
          )}
          {visibleMembers !== null && (
            <ul className="items">
              {visibleMembers.map((m) => (
                <li key={m.userId}>
                  {m.userId}
                  <span className="meta">
                    {m.role}
                    {m.publicKey === null ? " · no keys yet" : ""}
                  </span>
                  {canManage && m.role === "member" && (
                    <PromoteMember orgId={openOrg.org.id} userId={m.userId} onPromoted={() => {
                      if (orgLoadGeneration.current !== membersGeneration) return;
                      setMembers((rows) => rows?.map((row) =>
                        row.userId === m.userId ? { ...row, role: "admin" } : row) ?? null);
                      setNotice(`${m.userId} is now an admin.`);
                    }} />
                  )}
                </li>
              ))}
            </ul>
          )}
          {canManage && sponsoredAvailable === true && (
            <section aria-labelledby="sponsored-heading">
              <h3 id="sponsored-heading">Sponsored Cloud seats</h3>
              <p className="muted">Seat changes are quoted before checkout and take effect only after the provider confirms payment.</p>
              {sponsoredSeats.length === 0 ? <p className="muted">No sponsored seats are active.</p> : (
                <ul className="items">
                  {sponsoredSeats.map((seat) => {
                    const transitionStatus = seat.foundingTransitionStatus;
                    const transitionReason = seat.foundingTransitionReason === "provider_authentication"
                      ? "Stripe credentials or permissions need attention"
                      : seat.foundingTransitionReason === "provider_malformed"
                        ? "the provider schedule could not be verified"
                        : seat.foundingTransitionReason === "invoice_price_mismatch"
                          ? "the renewal price did not match"
                          : seat.foundingTransitionReason === "invoice_boundary_missing"
                            ? "the renewal period could not be verified"
                            : seat.foundingTransitionReason === null ? "" : "the transition needs to be checked";
                    const transitionCopy = transitionStatus === null ? "" :
                      seat.foundingPriceEndEpoch === null || seat.standardRenewalAmountPence === null
                        ? ` · founding transition date is not verified${transitionReason === "" ? "" : `; ${transitionReason}`}`
                        : ` · founding price until ${new Date(seat.foundingPriceEndEpoch * 1000).toLocaleDateString("en-GB")}, then ${new Intl.NumberFormat("en-GB", { style: "currency", currency: "GBP" }).format(seat.standardRenewalAmountPence / 100)} (${transitionStatus === "scheduled" ? "scheduled" : transitionStatus === "not_required" ? "no transition required" : `not yet confirmed${transitionReason === "" ? "" : `: ${transitionReason}`}`})`;
                    return <li key={seat.seatId}>{seat.beneficiaryId}<span className="meta">{seat.state} · {seat.offer}{seat.effectiveUntil === null ? " · ongoing" : ` · ends ${new Date(seat.effectiveUntil * 1000).toLocaleDateString("en-GB")}`}{transitionCopy}</span></li>;
                  })}
                </ul>
              )}
              {orgs !== null && <SponsoredTransferStart sourceOrganizationId={openOrg.org.id} seats={sponsoredSeats} organisations={orgs.map((row) => row.org)} />}
              <form className="row" onSubmit={(e) => { e.preventDefault(); void addSponsoredSeat(); }}>
                <label>Change <select value={sponsoredAction} onChange={(e) => { setSponsoredQuote(null); setSponsoredAction(e.target.value as "add" | "remove" | "replace"); }} disabled={sponsoredBusy}><option value="add">Add seat</option><option value="remove">Remove seat</option><option value="replace">Replace seat</option></select></label>
                <label>Beneficiary user id<input value={sponsoredBeneficiary} onChange={(e) => { setSponsoredQuote(null); setSponsoredBeneficiary(e.target.value); }} disabled={sponsoredBusy} /></label>
                {sponsoredAction === "replace" && <label>Replacement user id<input value={sponsoredReplacement} onChange={(e) => { setSponsoredQuote(null); setSponsoredReplacement(e.target.value); }} disabled={sponsoredBusy} /></label>}
                {sponsoredAction !== "add" && <label>Effective until<input type="date" value={sponsoredUntil} onChange={(e) => { setSponsoredQuote(null); setSponsoredUntil(e.target.value); }} disabled={sponsoredBusy} required /></label>}
                {sponsoredQuote !== null && (
                  <div role="status" className="notice">
                    <p>
                      {sponsoredAction === "remove"
                        ? "This schedules removal of the named seat. The current subscription charge continues until the effective date."
                        : <>
                            {new Intl.NumberFormat("en-GB", { style: "currency", currency: sponsoredQuote.currency.toUpperCase() }).format(sponsoredQuote.amountPence / 100)} per {sponsoredQuote.interval}.
                            {sponsoredQuote.founding
                              ? ` Founding price applies ${sponsoredQuote.foundingTerm}; after that, ${new Intl.NumberFormat("en-GB", { style: "currency", currency: sponsoredQuote.currency.toUpperCase() }).format(sponsoredQuote.nextRenewalAmountPence / 100)} per ${sponsoredQuote.interval}.`
                              : " This is the standard recurring price."}
                          </>}
                    </p>
                    <button
                      type="button"
                      onClick={() => {
                        sponsoredAttempt.current = null;
                        setSponsoredQuote(null);
                      }}
                      disabled={sponsoredBusy}
                    >
                      Change quote
                    </button>
                  </div>
                )}
                <button type="submit" disabled={sponsoredBusy || sponsoredBeneficiary.trim() === "" || (sponsoredAction === "replace" && sponsoredReplacement.trim() === "")}>{sponsoredBusy ? "Preparing…" : sponsoredQuote !== null ? "Continue to checkout" : sponsoredAction === "add" ? "Review seat price" : sponsoredAction === "remove" ? "Review removal" : "Review replacement"}</button>
              </form>
            </section>
          )}
          {canManage && (
            <form
              className="row"
              onSubmit={(e) => {
                e.preventDefault();
                void invite(openOrg);
              }}
            >
              <label>
                Invite by email
                <input
                  type="email"
                  value={email}
                  onChange={(e) => setEmail(e.target.value)}
                  placeholder="teammate@example.com"
                  disabled={inviteBusy}
                />
              </label>
              <button type="submit" disabled={inviteBusy || email.trim() === ""}>
                {inviteBusy ? "Inviting…" : "Invite"}
              </button>
            </form>
          )}
          {["owner", "admin"].includes(openOrg.org.role) &&
            plan?.effectiveTier === "team" && (
            <section aria-labelledby="audit-heading">
              <h3 id="audit-heading">Audit log</h3>
              {auditLoading && (
                <p role="status" className="muted">Loading audit log…</p>
              )}
              {auditError !== null && (
                <p role="alert">Could not load audit log: {auditError}</p>
              )}
              {(auditError !== null || auditLoading) && (
                <button
                  disabled={auditLoading}
                  onClick={() => void loadAudit(openOrg.org.id, orgLoadGeneration.current, nextAuditLimit)}
                >
                  Retry audit log
                </button>
              )}
              {audit !== null && (audit.length === 0 ? (
                <p className="muted">No events yet.</p>
              ) : (
                <>
                  <p className="muted">Showing {audit.length} most recent events.</p>
                  <ul>
                    {audit.map((ev) => (
                      <li key={ev.id}>
                        <code>{ev.at}</code> {ev.action} - {ev.actor}
                        {ev.target !== null ? ` → ${ev.target}` : ""}
                        {ev.envId !== null ? ` (env ${ev.envId})` : ""}
                        {ev.detail !== null ? ` - ${ev.detail}` : ""}
                      </li>
                    ))}
                  </ul>
                  {auditHasMore && !auditLoading && (
                    <button
                      onClick={() => void loadAudit(openOrg.org.id, orgLoadGeneration.current, nextAuditLimit)}
                    >
                      Load older audit events
                    </button>
                  )}
                </>
              ))}
            </section>
          )}
        </>
      )}
    </section>
  );
}
