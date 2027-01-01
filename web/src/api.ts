// Share-link fetch. Same-origin relative path (a Vite dev proxy points `/shares` at the API in
// dev; production is same-origin), so the CSP stays `connect-src 'self'`.
//
// The GET burns a view server-side, so callers must fetch exactly once, on an explicit user action.

import { bytesToStandardB64, standardB64ToBytes } from "./base64";
import type { SecretEntry } from "./vault";

// Authed requests send the httpOnly session cookie. Same-origin (dev proxy) keeps CSP tight.
const CREDS: RequestInit = { credentials: "include" };

/**
 * The server could not be reached at all: the request never got an answer, as opposed to getting
 * an unwelcome one.
 *
 * Worth its own type because in a secrets manager the difference between those two is the whole
 * question a worried person is asking. The browser's own wording for this is "Failed to fetch",
 * which reads like the data failed rather than the connection, and someone looking at it has no
 * way to tell whether the service is down or their vault is broken. Only one of those is
 * frightening, and it is not the one that is happening.
 *
 * The reassurance is about the design, not about their machine. An earlier wording promised
 * secrets were "still encrypted on your device", which is a claim about a local copy that need
 * not exist: this fires on a fresh browser before anything has been downloaded. What is always
 * true is that the server never held anything readable, so that is what it says.
 */
export class ServerUnreachableError extends Error {
  constructor(cause: unknown) {
    super(
      "Could not reach the server. This is a connection problem and says nothing about your " +
        "data: Sotto encrypts secrets before they leave your device, so nothing readable is " +
        "stored anywhere else.",
    );
    this.name = "ServerUnreachableError";
    this.cause = cause;
  }
}

/**
 * `fetch`, with an unreachable server reported as one.
 *
 * `fetch` rejects only for network-level failures: an HTTP error, however unwelcome, resolves
 * normally. So every rejection caught here means no answer arrived rather than a bad one, and
 * the distinction needs no guessing.
 *
 * Deliberately not matched on the message, which is browser-specific and would rot: Chrome says
 * "Failed to fetch", Firefox "NetworkError when attempting to fetch resource", Node "fetch
 * failed". The type is the contract; the wording is not.
 */
/**
 * Read a response body, reporting a connection that died mid-answer as unreachable too.
 *
 * `request` below only covers the part up to the headers. A connection dropped after them
 * rejects here instead, in `json()` or `text()`, and would otherwise reach the user as the same
 * raw browser wording the wrapper exists to replace. The failure is identical from where they
 * are sitting, so the message should be as well.
 */
async function readBody<T>(read: () => Promise<T>): Promise<T> {
  try {
    return await read();
  } catch (cause) {
    if (cause instanceof Error && cause.name === "AbortError") {
      throw cause;
    }
    // A body that is present but malformed is the server misbehaving rather than the network,
    // and mislabelling it would send somebody to check their wifi over a server bug.
    if (cause instanceof SyntaxError) {
      throw new Error("The server sent a response this app could not read.");
    }
    throw new ServerUnreachableError(cause);
  }
}

async function request(path: string, init: RequestInit = CREDS): Promise<Response> {
  try {
    // Access has its own version in the URL.
    if (path.startsWith("/integrations/access/")) return await fetch(path, init);
    const headers = new Headers(init.headers);
    headers.set("Sotto-API-Version", "1");
    return await fetch(path, { ...init, headers });
  } catch (cause) {
    // An abort is the caller's own doing and already means something to them; only a genuine
    // network failure gets rewritten. Matched on the name alone: browsers reject with a
    // DOMException, but a polyfilled or cross-realm signal need not, and narrowing to that type
    // would relabel a deliberate cancellation as the server being unreachable.
    if (cause instanceof Error && cause.name === "AbortError") {
      throw cause;
    }
    throw new ServerUnreachableError(cause);
  }
}

async function authedJson<T>(path: string): Promise<T> {
  const resp = await request(path, CREDS);
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  return (await readBody(() => resp.json())) as T;
}

/// The current session's user, or `null` if not logged in.
export async function me(): Promise<{ userId: string } | null> {
  const resp = await request("/auth/me", CREDS);
  if (resp.status === 401) {
    return null;
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { user_id: string };
  return { userId: body.user_id };
}

export async function logout(): Promise<void> {
  const resp = await request("/auth/logout", { method: "POST", ...CREDS });
  if (!resp.ok) {
    // The session cookie is httpOnly, so only the server can clear it; report failure rather than
    // letting callers assume the session is gone.
    throw new Error(`server error (${resp.status})`);
  }
}

export type EligibilityState =
  | "free"
  | "pending_initial_payment"
  | "paid"
  | "renewal_recovery"
  | "export_only"
  | "expired"
  | "unavailable";

export interface EligibilityView {
  state: EligibilityState;
  accountInitialized: boolean;
  billingAvailable: boolean;
  paidThroughEpoch: number | null;
  recoveryUntilEpoch: number | null;
  exportUntilEpoch: number | null;
  actions: { setup: boolean; billing: boolean; export: boolean; revoke: boolean };
  payer: "personal" | null;
  deploymentMode: "cloud" | "self_hosted";
}

export async function fetchEligibility(): Promise<EligibilityView> {
  const body = await authedJson<{
    state: EligibilityState;
    account_initialized: boolean;
    billing_available: boolean;
    paid_through_epoch: number | null;
    recovery_until_epoch: number | null;
    export_until_epoch: number | null;
    actions: { setup: boolean; billing: boolean; export: boolean; revoke: boolean };
    payer: "personal" | null;
    deployment_mode: "cloud" | "self_hosted";
  }>("/account/eligibility");
  return {
    state: body.state,
    accountInitialized: body.account_initialized,
    billingAvailable: body.billing_available,
    paidThroughEpoch: body.paid_through_epoch,
    recoveryUntilEpoch: body.recovery_until_epoch,
    exportUntilEpoch: body.export_until_epoch,
    actions: body.actions,
    payer: body.payer,
    deploymentMode: body.deployment_mode,
  };
}

export interface CloudNotice {
  noticeId: string;
  kind: string;
  channel: string;
  content: {
    title: string;
    detail: string;
    effectiveAtEpoch: number | null;
    deadlineEpoch: number | null;
    amountPence: number | null;
    priceInterval?: string | null;
  };
  dueAtEpoch: number;
  status: string;
  lastErrorCode: string | null;
  deliveredAtEpoch: number | null;
  createdAtEpoch: number;
}

export interface PayerTransferCapabilities {
  available: boolean;
  setupAvailable: boolean;
}

export async function fetchPayerTransferCapabilities(): Promise<PayerTransferCapabilities> {
  const body = await authedJson<{
    payer_transfers_available?: unknown;
    payer_transfer_setup_available?: unknown;
  }>("/server/info");
  // Older servers do not advertise transfer journeys. Missing or malformed flags fail closed.
  return {
    available: body.payer_transfers_available === true,
    setupAvailable: body.payer_transfer_setup_available === true,
  };
}

export interface PayerTransferQuote {
  quoteId: string;
  quoteVersion: number;
  quoteExpiresAtEpoch: number;
  beneficiaryId: string;
  counterpartyUserId: string;
  sourceKind: "personal" | "sponsor";
  sourceOrganizationId: string | null;
  destinationKind: "personal" | "sponsor";
  destinationOrganizationId: string | null;
  offer: BillingOffer;
  amountPence: number;
  currency: string;
  interval: string;
  effectiveFrom: number;
  creditPence: number;
  founding: boolean;
}

export interface PayerTransfer {
  transferId: string;
  beneficiaryId: string;
  participantRole: "initiator" | "counterparty";
  sourceKind: "personal" | "sponsor";
  sourceOrganizationId: string | null;
  destinationKind: "personal" | "sponsor";
  destinationOrganizationId: string | null;
  offer: BillingOffer;
  amountPence: number;
  currency: string;
  interval: string;
  effectiveFrom: number;
  quoteExpiresAtEpoch: number;
  consentExpiresAtEpoch: number;
  personalPaymentSetupNeeded: boolean;
  state: string;
  resultCode: string | null;
}

function parsePayerTransfer(body: {
  transfer_id: string;
  beneficiary_id: string;
  participant_role: "initiator" | "counterparty";
  source_kind: "personal" | "sponsor";
  source_organization_id: string | null;
  destination_kind: "personal" | "sponsor";
  destination_organization_id: string | null;
  offer: BillingOffer;
  amount_pence: number;
  currency: string;
  interval: string;
  effective_from: number;
  quote_expires_at_epoch: number;
  consent_expires_at_epoch: number;
  personal_payment_setup_needed: boolean;
  state: string;
  result_code: string | null;
}): PayerTransfer {
  return {
    transferId: body.transfer_id,
    beneficiaryId: body.beneficiary_id,
    participantRole: body.participant_role,
    sourceKind: body.source_kind,
    sourceOrganizationId: body.source_organization_id,
    destinationKind: body.destination_kind,
    destinationOrganizationId: body.destination_organization_id,
    offer: body.offer,
    amountPence: body.amount_pence,
    currency: body.currency,
    interval: body.interval,
    effectiveFrom: body.effective_from,
    quoteExpiresAtEpoch: body.quote_expires_at_epoch,
    consentExpiresAtEpoch: body.consent_expires_at_epoch,
    personalPaymentSetupNeeded: body.personal_payment_setup_needed,
    state: body.state,
    resultCode: body.result_code,
  };
}

export async function fetchPayerTransfers(before?: string): Promise<{
  transfers: PayerTransfer[];
  nextCursor: string | null;
}> {
  const query = new URLSearchParams({ limit: "50" });
  if (before !== undefined) query.set("before", before);
  const body = await authedJson<{
    transfers: Parameters<typeof parsePayerTransfer>[0][];
    next_cursor: string | null;
  }>(`/billing/transfers?${query.toString()}`);
  return {
    transfers: body.transfers.map(parsePayerTransfer),
    nextCursor: body.next_cursor,
  };
}

export async function fetchPayerTransfer(transferId: string): Promise<PayerTransfer> {
  return parsePayerTransfer(
    await authedJson<Parameters<typeof parsePayerTransfer>[0]>(
      `/billing/transfers/${encodeURIComponent(transferId)}`,
    ),
  );
}

export async function quotePayerTransfer(input: {
  beneficiaryId: string;
  counterpartyUserId: string;
  destinationKind: "personal" | "sponsor";
  destinationOrganizationId?: string;
}): Promise<PayerTransferQuote> {
  const body = await postJson<{
    quote_id: string;
    quote_version: number;
    quote_expires_at_epoch: number;
    beneficiary_id: string;
    source_kind: "personal" | "sponsor";
    source_organization_id: string | null;
    destination_kind: "personal" | "sponsor";
    destination_organization_id: string | null;
    offer: BillingOffer;
    amount_pence: number;
    currency: string;
    interval: string;
    effective_from: number;
    credit_pence: number;
    founding: boolean;
  }>("/billing/transfers/quote", {
    beneficiary_id: input.beneficiaryId,
    counterparty_user_id: input.counterpartyUserId,
    destination_kind: input.destinationKind,
    destination_organization_id: input.destinationOrganizationId ?? null,
  });
  return {
    quoteId: body.quote_id,
    quoteVersion: body.quote_version,
    quoteExpiresAtEpoch: body.quote_expires_at_epoch,
    beneficiaryId: body.beneficiary_id,
    counterpartyUserId: input.counterpartyUserId,
    sourceKind: body.source_kind,
    sourceOrganizationId: body.source_organization_id,
    destinationKind: body.destination_kind,
    destinationOrganizationId: body.destination_organization_id,
    offer: body.offer,
    amountPence: body.amount_pence,
    currency: body.currency,
    interval: body.interval,
    effectiveFrom: body.effective_from,
    creditPence: body.credit_pence,
    founding: body.founding,
  };
}

export async function beginPayerTransfer(input: {
  quote: PayerTransferQuote;
  idempotencyKey: string;
}): Promise<PayerTransfer> {
  const quote = input.quote;
  const body = await postJson<Parameters<typeof parsePayerTransfer>[0]>("/billing/transfers", {
    beneficiary_id: quote.beneficiaryId,
    counterparty_user_id: quote.counterpartyUserId,
    destination_kind: quote.destinationKind,
    destination_organization_id: quote.destinationOrganizationId,
    quote_id: quote.quoteId,
    quote_version: quote.quoteVersion,
    quote_expires_at_epoch: quote.quoteExpiresAtEpoch,
    idempotency_key: input.idempotencyKey,
  });
  return parsePayerTransfer(body);
}

export async function acceptPayerTransfer(transferId: string): Promise<PayerTransfer> {
  return parsePayerTransfer(
    await postJson<Parameters<typeof parsePayerTransfer>[0]>(
      `/billing/transfers/${encodeURIComponent(transferId)}/accept`,
      {},
    ),
  );
}

export async function withdrawPayerTransfer(transferId: string): Promise<PayerTransfer> {
  return parsePayerTransfer(
    await postJson<Parameters<typeof parsePayerTransfer>[0]>(
      `/billing/transfers/${encodeURIComponent(transferId)}/withdraw`,
      {},
    ),
  );
}

export async function createPayerTransferPaymentSetup(
  transferId: string,
): Promise<{ checkoutUrl: string | null }> {
  const body = await postJson<{ checkout_url: string | null }>(
    `/billing/transfers/${encodeURIComponent(transferId)}/payment-method`,
    {},
  );
  return { checkoutUrl: body.checkout_url };
}

export async function fetchCloudNotices(): Promise<CloudNotice[]> {
  const body = await authedJson<Array<{
    notice_id: string;
    kind: string;
    channel: string;
    content: {
      title: string;
      detail: string;
      effective_at_epoch: number | null;
      deadline_epoch: number | null;
      amount_pence: number | null;
      price_interval?: string | null;
    };
    due_at_epoch: number;
    status: string;
    last_error_code: string | null;
    delivered_at_epoch: number | null;
    created_at_epoch: number;
  }>>(
    "/account/notices",
  );
  return body.map((notice) => ({
    noticeId: notice.notice_id,
    kind: notice.kind,
    channel: notice.channel,
    content: {
      title: notice.content.title,
      detail: notice.content.detail,
      effectiveAtEpoch: notice.content.effective_at_epoch,
      deadlineEpoch: notice.content.deadline_epoch,
      amountPence: notice.content.amount_pence,
      priceInterval: notice.content.price_interval ?? null,
    },
    dueAtEpoch: notice.due_at_epoch,
    status: notice.status,
    lastErrorCode: notice.last_error_code,
    deliveredAtEpoch: notice.delivered_at_epoch,
    createdAtEpoch: notice.created_at_epoch,
  }));
}

export interface VerifiedContactStatus {
  contactId: string;
  maskedDestination: string;
  verifiedAtEpoch: number;
}

export interface CloudContactStatus {
  email: VerifiedContactStatus | null;
  latestDelivery?: {
    state: CloudEmailDeliveryState;
    updatedAtEpoch: number;
  } | null;
  pendingExpiresAtEpoch: number | null;
  enrolmentAvailable: boolean;
}

export type CloudEmailDeliveryState =
  | "queued"
  | "accepted"
  | "delivery_unknown"
  | "delivered"
  | "failed"
  | "bounced"
  | "suppressed";

export class UnsupportedCloudContactError extends Error {
  constructor() {
    super("Email contact settings require a newer Sotto server version.");
    this.name = "UnsupportedCloudContactError";
  }
}

export async function fetchCloudContactStatus(): Promise<CloudContactStatus> {
  const response = await request("/account/contacts", CREDS);
  if (response.status === 404) throw new UnsupportedCloudContactError();
  if (!response.ok) throw new Error(`server error (${response.status})`);
  const body = await readBody(() => response.json()) as {
    email: {
      contact_id: string;
      masked_destination: string;
      verified_at_epoch: number;
    } | null;
    latest_delivery?: {
      state: CloudEmailDeliveryState;
      updated_at_epoch: number;
    } | null;
    pending_expires_at_epoch: number | null;
    enrolment_available: boolean;
  };
  return {
    email: body.email === null ? null : {
      contactId: body.email.contact_id,
      maskedDestination: body.email.masked_destination,
      verifiedAtEpoch: body.email.verified_at_epoch,
    },
    latestDelivery: body.latest_delivery == null ? null : {
      state: body.latest_delivery.state,
      updatedAtEpoch: body.latest_delivery.updated_at_epoch,
    },
    pendingExpiresAtEpoch: body.pending_expires_at_epoch,
    enrolmentAvailable: body.enrolment_available === true,
  };
}

export async function startCloudContactVerification(email: string, idempotencyKey: string): Promise<void> {
  await postJson<{ accepted: boolean }>("/account/contacts/verification", {
    email,
    idempotency_key: idempotencyKey,
  }, true);
}

export async function confirmCloudContactVerification(token: string): Promise<boolean> {
  const result = await postJson<{ verified: boolean }>(
    "/account/contacts/verification/confirm",
    { token },
    true,
  );
  return result.verified;
}

export async function revokeCloudContact(): Promise<void> {
  const resp = await request("/account/contacts", { method: "DELETE", ...CREDS });
  if (resp.status === 404) throw new UnsupportedCloudContactError();
  if (!resp.ok) throw new Error(`server error (${resp.status})`);
}

export type PersonalBillingTerm = "monthly" | "annual";
export type BillingOffer =
  | "standard_monthly"
  | "standard_annual"
  | "founding_monthly"
  | "founding_annual";
export type PersonalBillingOffer = BillingOffer;

export interface PersonalQuote {
  offer: BillingOffer;
  amountPence: number;
  currency: string;
  interval: string;
  taxTreatment: string;
  quoteVersion: number;
  quoteExpiresAtEpoch: number;
  founding: boolean;
  foundingRemainingPlaces: number | null;
  foundingTerm: string | null;
  nextRenewalAmountPence: number;
}

export async function fetchPersonalQuote(term: PersonalBillingTerm): Promise<PersonalQuote> {
  const offer = term === "monthly" ? "standard_monthly" : "standard_annual";
  const body = await authedJson<{
    offer: BillingOffer;
    amount_pence: number;
    currency: string;
    interval: string;
    tax_treatment: string;
    quote_version: number;
    quote_expires_at_epoch: number;
    founding: boolean;
    founding_remaining_places: number | null;
    founding_term: string | null;
    next_renewal_amount_pence: number;
  }>(`/billing/personal/quote?offer=${encodeURIComponent(offer)}`);
  return {
    offer: body.offer,
    amountPence: body.amount_pence,
    currency: body.currency,
    interval: body.interval,
    taxTreatment: body.tax_treatment,
    quoteVersion: body.quote_version,
    quoteExpiresAtEpoch: body.quote_expires_at_epoch,
    founding: body.founding,
    foundingRemainingPlaces: body.founding_remaining_places,
    foundingTerm: body.founding_term,
    nextRenewalAmountPence: body.next_renewal_amount_pence,
  };
}

export interface PersonalCheckoutResult {
  operationId: string;
  state: string;
  checkoutUrl: string | null;
}

export async function createPersonalCheckout(input: {
  offer: BillingOffer;
  idempotencyKey: string;
  quoteVersion: number;
  quoteExpiresAtEpoch: number;
  returnUrl: string;
}): Promise<PersonalCheckoutResult> {
  const body = await postJson<{
    operation_id: string;
    state: string;
    checkout_url: string | null;
  }>("/billing/personal/checkout", {
    offer: input.offer,
    idempotency_key: input.idempotencyKey,
    quote_version: input.quoteVersion,
    quote_expires_at_epoch: input.quoteExpiresAtEpoch,
    return_url: input.returnUrl,
  });
  return { operationId: body.operation_id, state: body.state, checkoutUrl: body.checkout_url };
}

export interface PersonalOperation {
  operationId: string;
  offer: string;
  state: string;
  checkoutUrl: string | null;
}

export async function fetchPersonalOperation(operationId: string): Promise<PersonalOperation> {
  const body = await authedJson<{
    operation_id: string;
    offer: string;
    state: string;
    checkout_url: string | null;
  }>(`/billing/personal/operations/${encodeURIComponent(operationId)}`);
  return {
    operationId: body.operation_id,
    offer: body.offer,
    state: body.state,
    checkoutUrl: body.checkout_url,
  };
}

export interface PersonalLifecycle {
  state: string;
  paidThroughDate: string | null;
  cancelAtPeriodEnd: boolean;
  portalUrl: string | null;
  foundingPriceEndEpoch: number | null;
  standardRenewalAmountPence: number | null;
  foundingTransitionStatus: string | null;
  foundingTransitionReason: string | null;
}

export async function fetchPersonalLifecycle(): Promise<PersonalLifecycle> {
  return parsePersonalLifecycle(await authedJson<PersonalLifecycleResponse>("/billing/personal/lifecycle"));
}

export async function createPersonalPortal(): Promise<PersonalLifecycle> {
  return parsePersonalLifecycle(await postJson<PersonalLifecycleResponse>("/billing/personal/portal", {}));
}

export async function cancelPersonalBilling(idempotencyKey: string): Promise<PersonalLifecycle> {
  return parsePersonalLifecycle(
    await postJson<PersonalLifecycleResponse>("/billing/personal/cancel", {
      idempotency_key: idempotencyKey,
    }),
  );
}

interface PersonalLifecycleResponse {
  state: string;
  paid_through_date: string | null;
  cancel_at_period_end: boolean;
  portal_url: string | null;
  founding_price_end_epoch: number | null;
  standard_renewal_amount_pence: number | null;
  founding_transition_status: string | null;
  founding_transition_reason: string | null;
}

function parsePersonalLifecycle(body: PersonalLifecycleResponse): PersonalLifecycle {
  return {
    state: body.state,
    paidThroughDate: body.paid_through_date,
    cancelAtPeriodEnd: body.cancel_at_period_end,
    portalUrl: body.portal_url,
    foundingPriceEndEpoch: body.founding_price_end_epoch,
    standardRenewalAmountPence: body.standard_renewal_amount_pence,
    foundingTransitionStatus: body.founding_transition_status,
    foundingTransitionReason: body.founding_transition_reason,
  };
}

export interface RefundRequest {
  requestId: string;
  state: string;
  reason: string;
  amountPence: number | null;
  fullRefundRequested: boolean;
  preservePaidTerm: boolean;
  effectiveAtEpoch: number | null;
}

function parseRefund(body: {
  request_id: string;
  state: string;
  reason: string;
  amount_pence: number | null;
  full_refund_requested: boolean;
  preserve_paid_term: boolean;
  effective_at_epoch: number | null;
}): RefundRequest {
  return {
    requestId: body.request_id,
    state: body.state,
    reason: body.reason,
    amountPence: body.amount_pence,
    fullRefundRequested: body.full_refund_requested,
    preservePaidTerm: body.preserve_paid_term,
    effectiveAtEpoch: body.effective_at_epoch,
  };
}

export async function requestPersonalRefund(input: {
  reason: string;
  amountPence?: number;
  fullRefund: boolean;
  idempotencyKey: string;
}): Promise<RefundRequest> {
  return parseRefund(
    await postJson("/billing/personal/refunds", {
      reason: input.reason,
      amount_pence: input.amountPence ?? null,
      full_refund: input.fullRefund,
      idempotency_key: input.idempotencyKey,
    }),
  );
}

export async function fetchPersonalRefund(requestId: string): Promise<RefundRequest> {
  return parseRefund(await authedJson(`/billing/personal/refunds/${encodeURIComponent(requestId)}`));
}

export interface SponsoredSeat {
  seatId: string;
  beneficiaryId: string;
  offer: string;
  effectiveFrom: number;
  effectiveUntil: number | null;
  state: string;
  foundingPriceEndEpoch: number | null;
  standardRenewalAmountPence: number | null;
  foundingTransitionStatus: string | null;
  foundingTransitionReason: string | null;
}

export async function fetchSponsoredSeats(orgId: string): Promise<SponsoredSeat[]> {
  const rows = await authedJson<Array<{
    seat_id: string; beneficiary_id: string; offer: string;
    effective_from: number; effective_until: number | null; state: string;
    founding_price_end_epoch: number | null;
    standard_renewal_amount_pence: number | null;
    founding_transition_status: string | null;
    founding_transition_reason: string | null;
  }>>(`/orgs/${encodeURIComponent(orgId)}/billing/sponsored/seats`);
  return rows.map((row) => ({ seatId: row.seat_id, beneficiaryId: row.beneficiary_id, offer: row.offer, effectiveFrom: row.effective_from, effectiveUntil: row.effective_until, state: row.state, foundingPriceEndEpoch: row.founding_price_end_epoch, standardRenewalAmountPence: row.standard_renewal_amount_pence, foundingTransitionStatus: row.founding_transition_status, foundingTransitionReason: row.founding_transition_reason }));
}

export interface SponsoredQuote {
  action: string;
  offer: BillingOffer;
  seatCount: number;
  amountPence: number;
  currency: string;
  interval: string;
  quoteVersion: number;
  quoteExpiresAtEpoch: number;
  founding: boolean;
  foundingRemainingPlaces: number | null;
  foundingTerm: string | null;
  nextRenewalAmountPence: number;
}

export async function fetchSponsoredQuote(orgId: string, input: { action: string; offer: BillingOffer; beneficiaryIds: string[] }): Promise<SponsoredQuote> {
  const body = await postJson<{
    action: string; offer: BillingOffer; seat_count: number; amount_pence: number; currency: string; interval: string;
    quote_version: number; quote_expires_at_epoch: number;
    founding: boolean; founding_remaining_places: number | null; founding_term: string | null;
    next_renewal_amount_pence: number;
  }>(`/orgs/${encodeURIComponent(orgId)}/billing/sponsored/quote`, {
    action: input.action,
    offer: input.offer,
    beneficiary_ids: input.beneficiaryIds,
  });
  return {
    action: body.action,
    offer: body.offer,
    seatCount: body.seat_count,
    amountPence: body.amount_pence,
    currency: body.currency,
    interval: body.interval,
    quoteVersion: body.quote_version,
    quoteExpiresAtEpoch: body.quote_expires_at_epoch,
    founding: body.founding,
    foundingRemainingPlaces: body.founding_remaining_places,
    foundingTerm: body.founding_term,
    nextRenewalAmountPence: body.next_renewal_amount_pence,
  };
}

export async function createSponsoredCheckout(orgId: string, input: {
  action: string; offer: BillingOffer; beneficiaryId: string; replacementBeneficiaryId?: string;
  quoteVersion: number; quoteExpiresAtEpoch: number; effectiveFrom: number; effectiveUntil?: number;
  idempotencyKey: string; returnUrl: string;
}): Promise<{ operationId: string; state: string; checkoutUrl: string | null }> {
  const body = await postJson<{ operation_id: string; state: string; provider_checkout_url: string | null }>(`/orgs/${encodeURIComponent(orgId)}/billing/sponsored/checkout`, {
    action: input.action, offer: input.offer, beneficiary_id: input.beneficiaryId, replacement_beneficiary_id: input.replacementBeneficiaryId ?? null,
    quote_version: input.quoteVersion, quote_expires_at_epoch: input.quoteExpiresAtEpoch, effective_from: input.effectiveFrom,
    effective_until: input.effectiveUntil ?? null, idempotency_key: input.idempotencyKey, return_url: input.returnUrl,
  });
  return { operationId: body.operation_id, state: body.state, checkoutUrl: body.provider_checkout_url };
}

export interface ExportManifest {
  version: number;
  exportId: string;
  manifestHash: string;
  expiresAt: string;
  totalChunks: number;
  complete: boolean;
  projects: unknown[];
  environments: unknown[];
  notSharedEnvironmentIds: string[];
  omittedEnvironmentCount: number;
}

export async function startCloudExport(): Promise<ExportManifest> {
  const resp = await request("/account/export", { method: "POST", ...CREDS });
  if (!resp.ok) throw new Error(`export could not be started (server error ${resp.status})`);
  const body = await readBody(() => resp.json()) as {
    version: number; export_id: string; manifest_hash: string; expires_at: string;
    total_chunks: number; complete: boolean; projects: unknown[]; environments: unknown[];
    not_shared_environment_ids: string[]; omitted_environment_count: number;
  };
  return { version: body.version, exportId: body.export_id, manifestHash: body.manifest_hash,
    expiresAt: body.expires_at, totalChunks: body.total_chunks, complete: body.complete,
    projects: body.projects, environments: body.environments,
    notSharedEnvironmentIds: body.not_shared_environment_ids,
    omittedEnvironmentCount: body.omitted_environment_count };
}

export async function fetchCloudExportChunk(exportId: string, index: number): Promise<unknown> {
  return authedJson(`/account/export/${encodeURIComponent(exportId)}/chunks/${index}`);
}

async function postJson<T>(path: string, value: unknown, unsupportedOn404 = false): Promise<T> {
  const resp = await request(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(value),
    ...CREDS,
  });
  if (unsupportedOn404 && resp.status === 404) throw new UnsupportedCloudContactError();
  if (!resp.ok) throw new Error(`server error (${resp.status})`);
  return readBody(() => resp.json()) as Promise<T>;
}

export interface Account {
  /// KDF salt, needed to derive the master key.
  salt: Uint8Array;
  /// The account's X25519 private keys, sealed under the master key. Opening a vault-key grant
  /// needs the recovered private key, so the browser fetches this ciphertext alongside the salt.
  encPrivateKeys: Uint8Array;
}

/// The account's KDF salt + master-sealed private keys, or `null` if the account isn't set up.
export async function fetchAccount(): Promise<Account | null> {
  const resp = await request("/account", CREDS);
  if (resp.status === 404) {
    return null;
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { kdf_params: string; enc_private_keys: string };
  const kdf = JSON.parse(new TextDecoder().decode(standardB64ToBytes(body.kdf_params))) as {
    salt: number[];
  };
  return {
    salt: new Uint8Array(kdf.salt),
    encPrivateKeys: standardB64ToBytes(body.enc_private_keys),
  };
}

export interface Project {
  id: string;
  encName: Uint8Array;
  /// Owning organisation, or `null` for a personal project (team actions apply only when set).
  orgId: string | null;
}

export async function fetchProjects(): Promise<Project[]> {
  const rows = await authedJson<{ id: string; enc_name: string; org_id: string | null }[]>(
    "/projects",
  );
  return rows.map((r) => ({
    id: r.id,
    encName: standardB64ToBytes(r.enc_name),
    orgId: r.org_id,
  }));
}

export async function fetchEnvironmentProject(orgId: string, envId: string): Promise<string> {
  const path = `/orgs/${encodeURIComponent(orgId)}/environments/${encodeURIComponent(envId)}/project`;
  const response = await request(path);
  if (response.status === 404) throw new Error("Environment unavailable for this account.");
  if (!response.ok) throw new Error(`Could not open the environment (${response.status}).`);
  return readBody(() => response.json());
}

export interface Environment {
  id: string;
  encName: Uint8Array;
  /// The caller's OWN vault-key grant, or `null` if they hold none for this environment.
  encVaultKey: Uint8Array | null;
}

export async function fetchEnvironments(projectId: string): Promise<Environment[]> {
  const rows = await authedJson<
    { id: string; enc_name: string; enc_vault_key: string | null }[]
  >(`/projects/${encodeURIComponent(projectId)}/environments`);
  return rows.map((r) => ({
    id: r.id,
    encName: standardB64ToBytes(r.enc_name),
    encVaultKey: r.enc_vault_key ? standardB64ToBytes(r.enc_vault_key) : null,
  }));
}

/// The caller's own vault-key grant for an environment, or `null` if they have none (access
/// without a key: the org lets them see ciphertext, but nobody granted them the vault key).
export async function fetchMyGrant(envId: string): Promise<Uint8Array | null> {
  const resp = await request(`/environments/${encodeURIComponent(envId)}/grant`, CREDS);
  if (resp.status === 404) {
    return null;
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { enc_vault_key: string };
  return standardB64ToBytes(body.enc_vault_key);
}

export interface Org {
  id: string;
  encName: Uint8Array;
  /// The caller's own role in this org.
  role: string;
  /// The org key sealed to the caller, or `null` if not granted (names fall back to ids).
  encOrgKey: Uint8Array | null;
}

export async function fetchOrgs(): Promise<Org[]> {
  const rows = await authedJson<
    { id: string; enc_name: string; role: string; enc_org_key: string | null }[]
  >("/orgs");
  return rows.map((r) => ({
    id: r.id,
    encName: standardB64ToBytes(r.enc_name),
    role: r.role,
    encOrgKey: r.enc_org_key ? standardB64ToBytes(r.enc_org_key) : null,
  }));
}

export interface AgentPolicy {
  delegationsEnabled: boolean;
  revision: number;
}

async function parseAgentPolicy(resp: Response): Promise<AgentPolicy> {
  const body: unknown = await readBody(() => resp.json());
  if (
    typeof body !== "object" || body === null ||
    !("delegations_enabled" in body) || typeof body.delegations_enabled !== "boolean" ||
    !("revision" in body) || typeof body.revision !== "number" ||
    !Number.isSafeInteger(body.revision) || body.revision < 0
  ) {
    throw new Error("The server returned an invalid agent policy.");
  }
  return { delegationsEnabled: body.delegations_enabled, revision: body.revision };
}

export async function fetchAgentPolicy(orgId: string): Promise<AgentPolicy> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/agent-policy`, CREDS);
  if (!resp.ok) throw new Error(`Could not load the agent policy (${resp.status}).`);
  return parseAgentPolicy(resp);
}

export async function updateAgentPolicy(orgId: string, policy: AgentPolicy): Promise<AgentPolicy | null> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/agent-policy`, {
    ...CREDS,
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ delegations_enabled: policy.delegationsEnabled, revision: policy.revision }),
  });
  if (resp.status === 409) return null;
  if (!resp.ok) throw new Error(`Could not save the agent policy (${resp.status}).`);
  return parseAgentPolicy(resp);
}

export type OrganisationDeletionState =
  | "requested"
  | "cancelling_billing"
  | "retention"
  | "purging"
  | "recovering"
  | "failed"
  | "cancelled"
  | "completed";

export interface OrganisationDeletionStatus {
  state: OrganisationDeletionState;
  requestedAt: string;
  recoverableUntil: string;
  managedBackupExpiryBy: string | null;
  nextRetryAt: string | null;
  error: "billing_unavailable" | "billing_unknown" | "purge_failed" | null;
}

/// The client gate. It is deliberately separate from the server's own gate rather than derived
/// from it: the server answers 404 when deletion is off, which is indistinguishable from an
/// unknown organisation, so the client needs its own signal to explain the state rather than
/// report an error. Vite leaves this false when the deployment does not opt in explicitly.
export const organisationDeletionEnabled =
  import.meta.env.VITE_ORGANISATION_DELETION_ENABLED === "true";

function parseOrganisationDeletionStatus(body: {
  state: OrganisationDeletionState;
  requested_at: string;
  recoverable_until: string;
  managed_backup_expiry_by: string | null;
  next_retry_at: string | null;
  error: OrganisationDeletionStatus["error"];
}): OrganisationDeletionStatus {
  return {
    state: body.state,
    requestedAt: body.requested_at,
    recoverableUntil: body.recoverable_until,
    managedBackupExpiryBy: body.managed_backup_expiry_by,
    nextRetryAt: body.next_retry_at,
    error: body.error,
  };
}

function deletionResponseError(resp: Response, fallback: string): Error {
  const messages: Record<number, string> = {
    400: "Check the deletion confirmation and try again.",
    401: "Your session has expired. Sign in again.",
    403: "Only an organisation owner can manage deletion.",
    404: "The organisation deletion operation was not found.",
    409: "The organisation deletion cannot be changed in its current state.",
    503: "Deletion billing is not available yet. Try again later.",
  };
  return new Error(messages[resp.status] ?? fallback);
}

/// Read the current deletion operation. A missing operation is normal before the owner confirms.
export async function fetchOrganisationDeletionStatus(
  orgId: string,
): Promise<OrganisationDeletionStatus | null> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/deletion`, CREDS);
  if (resp.status === 404) {
    return null;
  }
  if (!resp.ok) {
    throw deletionResponseError(resp, "The deletion status could not be loaded. Try again.");
  }
  return parseOrganisationDeletionStatus(await readBody(() => resp.json()));
}

/// Submit the exact-id and subscription-cancellation confirmation for an organisation.
export async function requestOrganisationDeletion(
  orgId: string,
): Promise<OrganisationDeletionStatus> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/deletion`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      confirm_org_id: orgId,
      acknowledge_subscription_cancellation: true,
    }),
    ...CREDS,
  });
  if (!resp.ok) {
    throw deletionResponseError(resp, "The deletion request could not be completed. Try again.");
  }
  return parseOrganisationDeletionStatus(await readBody(() => resp.json()));
}

/// Ask an owner to recover an active deletion before purge begins.
export async function cancelOrganisationDeletion(
  orgId: string,
): Promise<OrganisationDeletionStatus> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/deletion/cancel`, {
    method: "POST",
    ...CREDS,
  });
  if (!resp.ok) {
    throw deletionResponseError(resp, "The deletion could not be cancelled. Try again.");
  }
  return parseOrganisationDeletionStatus(await readBody(() => resp.json()));
}

export interface Entitlements {
  tier: string;
  effectiveTier: string;
  trialEndsAt: string | null;
  limits: { maxMembers: number; maxOrgProjects: number } | null;
  /// Whether configured billing can still manage an existing subscription.
  billingEnabled: boolean;
  /// Whether new hosted purchases are enabled; falls back for servers that predate this field.
  purchasesEnabled: boolean;
}

/// The org's plan (tier, trial, limits), visible to any member.
export async function fetchEntitlements(orgId: string): Promise<Entitlements> {
  const r = await authedJson<{
    tier: string;
    effective_tier: string;
    trial_ends_at: string | null;
    limits: { max_members: number; max_org_projects: number } | null;
    billing_enabled: boolean;
    purchases_enabled?: boolean;
  }>(`/orgs/${encodeURIComponent(orgId)}/entitlements`);
  return {
    tier: r.tier,
    effectiveTier: r.effective_tier,
    trialEndsAt: r.trial_ends_at,
    limits: r.limits
      ? { maxMembers: r.limits.max_members, maxOrgProjects: r.limits.max_org_projects }
      : null,
    billingEnabled: r.billing_enabled,
    purchasesEnabled: r.purchases_enabled ?? r.billing_enabled,
  };
}

/// Start a Team subscription checkout (admin/owner); returns the Stripe Checkout page URL for the
/// browser to navigate to. The tier itself flips when the webhook confirms payment.
export async function createCheckout(orgId: string): Promise<string> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/billing/checkout`, {
    method: "POST",
    ...CREDS,
  });
  if (resp.status === 503) {
    throw new Error("billing is not configured on this server");
  }
  if (resp.status === 403) {
    throw new Error("managing billing requires the admin or owner role");
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { url: string };
  return body.url;
}

/// Open Stripe's customer portal (admin/owner) to manage or cancel the subscription; returns the
/// portal URL for the browser to navigate to.
export async function createPortal(orgId: string): Promise<string> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/billing/portal`, {
    method: "POST",
    ...CREDS,
  });
  if (resp.status === 503) {
    throw new Error("billing is not configured on this server");
  }
  if (resp.status === 403) {
    throw new Error("managing billing requires the admin or owner role");
  }
  if (resp.status === 400) {
    throw new Error("this organisation has no billing account yet");
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { url: string };
  return body.url;
}

export interface AuditEvent {
  id: number;
  actor: string;
  action: string;
  target: string | null;
  envId: string | null;
  detail: string | null;
  at: string;
}

/// The org's audit events, newest first (admins/owners only).
export async function fetchAudit(orgId: string, limit = 50): Promise<AuditEvent[]> {
  const rows = await authedJson<
    {
      id: number;
      actor: string;
      action: string;
      target: string | null;
      env_id: string | null;
      detail: string | null;
      at: string;
    }[]
  >(`/orgs/${encodeURIComponent(orgId)}/audit?limit=${limit}`);
  return rows.map((r) => ({
    id: r.id,
    actor: r.actor,
    action: r.action,
    target: r.target,
    envId: r.env_id,
    detail: r.detail,
    at: r.at,
  }));
}

/// Store (or replace) a member's sealed copy of the org key.
export async function grantOrgKey(
  orgId: string,
  userId: string,
  encOrgKey: Uint8Array,
): Promise<void> {
  const resp = await request(
    `/orgs/${encodeURIComponent(orgId)}/members/${encodeURIComponent(userId)}/org-key`,
    {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ enc_org_key: bytesToStandardB64(encOrgKey) }),
      ...CREDS,
    },
  );
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
}

export interface Member {
  userId: string;
  role: string;
  /// The member's public key (base64 kept raw for sealing), or `null` if not set up yet.
  publicKey: Uint8Array | null;
}

export async function fetchMembers(orgId: string): Promise<Member[]> {
  const rows = await authedJson<{ user_id: string; role: string; public_key: string | null }[]>(
    `/orgs/${encodeURIComponent(orgId)}/members`,
  );
  return rows.map((r) => ({
    userId: r.user_id,
    role: r.role,
    publicKey: r.public_key ? standardB64ToBytes(r.public_key) : null,
  }));
}

export async function promoteMember(orgId: string, userId: string): Promise<void> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/members/${encodeURIComponent(userId)}`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ role: "admin", expected_role: "member" }),
    ...CREDS,
  });
  if (resp.status === 409) {
    throw new Error("The organisation or role has changed. Reload the member list before trying again.");
  }
  if (!resp.ok) throw new Error(`Could not change the member’s role (${resp.status}).`);
}

export interface InvitedMember {
  userId: string;
  /// Their public key (for sealing the org key to them), or `null` if they haven't set up yet.
  publicKey: Uint8Array | null;
}

/// Invite an existing Sotto user into an org by email.
export async function inviteMember(orgId: string, email: string): Promise<InvitedMember> {
  const resp = await request(`/orgs/${encodeURIComponent(orgId)}/invites`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ email }),
    ...CREDS,
  });
  if (resp.status === 404) {
    throw new Error("no Sotto user with that email - they must sign up first");
  }
  if (resp.status === 409) {
    throw new Error("that user is already a member");
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { user_id: string; public_key: string | null };
  return {
    userId: body.user_id,
    publicKey: body.public_key ? standardB64ToBytes(body.public_key) : null,
  };
}

/// Store a member's vault-key grant for an environment (sharing).
export async function createGrant(
  envId: string,
  userId: string,
  encVaultKey: Uint8Array,
): Promise<void> {
  const resp = await request(`/environments/${encodeURIComponent(envId)}/grants`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ user_id: userId, enc_vault_key: bytesToStandardB64(encVaultKey) }),
    ...CREDS,
  });
  if (resp.status === 403) {
    throw new Error("only an admin or owner can share this environment");
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
}

export interface Snapshot {
  revision: number;
  secrets: SecretEntry[];
}

/// The full snapshot including its revision (rotation writes against this as `base_revision`).
export async function fetchSnapshot(envId: string): Promise<Snapshot> {
  const snap = await authedJson<{
    revision: number;
    secrets: {
      id: string;
      enc_name: string;
      enc_value: string;
      enc_data_key: string;
      version: number;
      deleted: boolean;
    }[];
  }>(`/environments/${encodeURIComponent(envId)}/secrets`);
  return {
    revision: snap.revision,
    secrets: snap.secrets.map((s) => ({
      id: s.id,
      encName: standardB64ToBytes(s.enc_name),
      encValue: standardB64ToBytes(s.enc_value),
      encDataKey: standardB64ToBytes(s.enc_data_key),
      version: s.version,
      deleted: s.deleted,
    })),
  };
}

export async function fetchSecrets(envId: string): Promise<SecretEntry[]> {
  return (await fetchSnapshot(envId)).secrets;
}

export interface HistoryRow {
  secretId: string;
  version: number;
  encDataKey: Uint8Array;
}

/// Every retained history version's (secret, version, data key) - rotation must rewrap them all.
export async function fetchHistory(envId: string): Promise<HistoryRow[]> {
  const rows = await authedJson<{ secret_id: string; version: number; enc_data_key: string }[]>(
    `/environments/${encodeURIComponent(envId)}/history`,
  );
  return rows.map((r) => ({
    secretId: r.secret_id,
    version: r.version,
    encDataKey: standardB64ToBytes(r.enc_data_key),
  }));
}

/// The user ids currently granted an environment (rotation re-grants exactly these).
export async function fetchGrantHolders(envId: string): Promise<string[]> {
  const rows = await authedJson<{ user_id: string }[]>(
    `/environments/${encodeURIComponent(envId)}/grants`,
  );
  return rows.map((r) => r.user_id);
}

export interface GrantDeadlineRevision {
  userId: string;
  grantGeneration: number;
  deadlineRevision: number;
}

export interface GrantDeadline {
  userId: string;
  grantGeneration: number;
  deadlineRevision: number | null;
  deadlineAt: string | null;
  status: "permanent" | "scheduled" | "overdue";
}

function grantDeadlinesPath(envId: string): string {
  return `/environments/${encodeURIComponent(envId)}/grant-deadlines`;
}

interface GrantDeadlineResponse {
  user_id: string;
  grant_generation: number;
  deadline_revision: number | null;
  deadline_at: string | null;
  status: GrantDeadline["status"];
}

function parseGrantDeadline(row: GrantDeadlineResponse): GrantDeadline {
  return {
    userId: row.user_id,
    grantGeneration: row.grant_generation,
    deadlineRevision: row.deadline_revision,
    deadlineAt: row.deadline_at,
    status: row.status,
  };
}

/// Older servers do not advertise assisted removal and retain the existing grant flow.
export async function fetchGrantDeadlines(envId: string): Promise<GrantDeadline[] | null> {
  const infoResponse = await request("/server/info");
  if (infoResponse.status === 404) return null;
  if (!infoResponse.ok) throw new Error(`Could not check server capabilities (${infoResponse.status}).`);
  const info = await readBody(() => infoResponse.json()) as { capabilities?: unknown };
  if (!Array.isArray(info.capabilities) || !info.capabilities.includes("assisted-removal-v1")) return null;

  const response = await request(grantDeadlinesPath(envId), { ...CREDS, cache: "no-store" });
  if (!response.ok) throw new Error(`Could not load removal deadlines (${response.status}).`);
  const body = await readBody(() => response.json()) as { items: GrantDeadlineResponse[] };
  return body.items.map(parseGrantDeadline);
}

export async function putGrantDeadline(
  envId: string,
  grant: GrantDeadline,
  deadlineAt: string | null,
): Promise<GrantDeadline> {
  const response = await request(`${grantDeadlinesPath(envId)}/${encodeURIComponent(grant.userId)}`, {
    method: "PUT",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      grant_generation: grant.grantGeneration,
      deadline_revision: grant.deadlineRevision,
      deadline_at: deadlineAt,
    }),
    ...CREDS,
  });
  if (response.status === 409 || response.status === 412) {
    throw new Error("The grant or removal deadline changed. Check the current deadline and try again.");
  }
  if (!response.ok) throw new Error(`Could not update the removal deadline (${response.status}).`);
  return parseGrantDeadline(await readBody(() => response.json()) as GrantDeadlineResponse);
}

export interface MachineTokenInfo {
  tokenId: string;
  name: string;
  publicKey: Uint8Array;
}

/// The environment's active machine tokens (rotation re-seals the new key to each).
export async function fetchMachineTokens(envId: string): Promise<MachineTokenInfo[]> {
  const rows = await authedJson<{ token_id: string; name: string; public_key: string }[]>(
    `/environments/${encodeURIComponent(envId)}/tokens`,
  );
  return rows.map((r) => ({
    tokenId: r.token_id,
    name: r.name,
    publicKey: standardB64ToBytes(r.public_key),
  }));
}

export interface RotatePayload {
  baseRevision: number;
  deadlineRevisions?: GrantDeadlineRevision[];
  grants: { userId: string; encVaultKey: Uint8Array }[];
  dataKeys: { secretId: string; encDataKey: Uint8Array }[];
  machineGrants: { tokenId: string; encVaultKey: Uint8Array }[];
  historyKeys: { secretId: string; version: number; encDataKey: Uint8Array }[];
}

/// Apply a key rotation (rewrapped keys + the replacement grant set) at a base revision.
export async function postRotate(envId: string, payload: RotatePayload): Promise<void> {
  const resp = await request(`/environments/${encodeURIComponent(envId)}/rotate`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      base_revision: payload.baseRevision,
      deadline_revisions: payload.deadlineRevisions?.map((row) => ({
        user_id: row.userId,
        grant_generation: row.grantGeneration,
        deadline_revision: row.deadlineRevision,
      })),
      grants: payload.grants.map((g) => ({
        user_id: g.userId,
        enc_vault_key: bytesToStandardB64(g.encVaultKey),
      })),
      data_keys: payload.dataKeys.map((d) => ({
        secret_id: d.secretId,
        enc_data_key: bytesToStandardB64(d.encDataKey),
      })),
      machine_grants: payload.machineGrants.map((m) => ({
        token_id: m.tokenId,
        enc_vault_key: bytesToStandardB64(m.encVaultKey),
      })),
      history_keys: payload.historyKeys.map((h) => ({
        secret_id: h.secretId,
        version: h.version,
        enc_data_key: bytesToStandardB64(h.encDataKey),
      })),
    }),
    ...CREDS,
  });
  if (resp.status === 412) {
    throw new Error("the environment changed while rotating - try again");
  }
  if (resp.status === 403) {
    throw new Error("only an admin or owner can rotate this environment");
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
}

/// Create a share link (session required); returns the public token.
export async function createShare(encBlob: Uint8Array, maxViews: number): Promise<string> {
  const resp = await request("/shares", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ enc_blob: bytesToStandardB64(encBlob), max_views: maxViews }),
    ...CREDS,
  });
  if (!resp.ok) {
    if (resp.headers.get("x-sotto-error-code") === "quota") {
      const explanation = (await readBody(() => resp.text())).trim();
      if (explanation !== "") {
        throw new Error(`Could not create the share link: ${explanation}`);
      }
    }
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as { token: string };
  return body.token;
}

export interface Share {
  encBlob: Uint8Array;
  passphraseSalt: Uint8Array | null;
}

/// Thrown when the link is unusable (invalid, expired, revoked, or already viewed → 404).
export class ShareUnavailable extends Error {}

interface ShareResponse {
  enc_blob: string;
  passphrase_salt: string | null;
}

export async function fetchShare(token: string): Promise<Share> {
  const resp = await request(`/shares/${encodeURIComponent(token)}`);
  if (resp.status === 404) {
    throw new ShareUnavailable(
      "This link is invalid, expired, revoked, or has already been viewed.",
    );
  }
  if (!resp.ok) {
    throw new Error(`server error (${resp.status})`);
  }
  const body = (await readBody(() => resp.json())) as ShareResponse;
  return {
    encBlob: standardB64ToBytes(body.enc_blob),
    passphraseSalt: body.passphrase_salt ? standardB64ToBytes(body.passphrase_salt) : null,
  };
}

export interface CommunityContributor {
  login: string;
  htmlUrl: string;
  contributions: number;
}

export interface Community {
  stars: number;
  forks: number;
  repoUrl: string;
  contributorCount: number;
  contributors: CommunityContributor[];
}

/// Public GitHub snapshot for the landing page. Same-origin (`/community`); returns `null` when
/// the server cannot reach GitHub and has nothing cached - the page then hides the counts.
export async function fetchCommunity(): Promise<Community | null> {
  try {
    const resp = await request("/community");
    if (!resp.ok) {
      return null;
    }
    const body = (await readBody(() => resp.json())) as {
      stars: number;
      forks: number;
      repo_url: string;
      contributor_count: number;
      contributors: { login: string; html_url: string; contributions: number }[];
    };
    return {
      stars: body.stars,
      forks: body.forks,
      repoUrl: body.repo_url,
      contributorCount: body.contributor_count,
      contributors: body.contributors.map((c) => ({
        login: c.login,
        htmlUrl: c.html_url,
        contributions: c.contributions,
      })),
    };
  } catch {
    return null;
  }
}

export interface AccessConnectionStatus {
  connection: "disconnected" | "active" | "registration_changed";
  pilot_admitted?: boolean;
  launch_url?: string;
  pending: {
    attempt_id: string;
    kind: "enable" | "rotate";
    state: "issued" | "staged" | "verified" | "expired";
  } | null;
}

function accessConnectionPath(orgId: string): string {
  return `/integrations/access/v1/orgs/${encodeURIComponent(orgId)}/connection`;
}

export async function fetchAccessConnection(orgId: string): Promise<AccessConnectionStatus | null> {
  const response = await request(accessConnectionPath(orgId), CREDS);
  if (response.status === 404) return null;
  if (!response.ok) throw new Error("Could not load the Access connection. Try again.");
  const status = await readBody(() => response.json()) as AccessConnectionStatus;
  if (status.launch_url) status.launch_url = safeAccessUrl(status.launch_url);
  return status;
}

function safeAccessUrl(value: string): string {
  const url = new URL(value);
  if (url.protocol !== "https:" || url.username || url.password) {
    throw new Error("The Access link must use HTTPS and contain no credentials.");
  }
  return url.href;
}

export async function fetchAccessPilotEntry(orgId: string): Promise<string | null> {
  const response = await request(`/integrations/access/v1/orgs/${encodeURIComponent(orgId)}/entry`, CREDS);
  if (!response.ok) return null;
  const data = await readBody(() => response.json()) as { launch_url: string };
  return safeAccessUrl(data.launch_url);
}

export async function startAccessConnection(
  orgId: string,
  action: "enable" | "rotate",
): Promise<{ attemptId: string; url: string }> {
  const response = await request(`${accessConnectionPath(orgId)}/${action}`, { ...CREDS, method: "POST" });
  if (response.status === 402) throw new Error("Your current Sotto Cloud eligibility does not allow this setup change.");
  if (!response.ok) throw new Error("Could not start Access setup. Refresh the connection and try again.");
  const data = await readBody(() => response.json()) as { attempt_id: string; handoff_url: string };
  return { attemptId: data.attempt_id, url: safeAccessUrl(data.handoff_url) };
}

export async function disconnectAccessConnection(orgId: string): Promise<void> {
  const response = await request(accessConnectionPath(orgId), { ...CREDS, method: "DELETE" });
  if (!response.ok) throw new Error("Could not disconnect Access. Refresh the connection and try again.");
}

export async function authoriseGrantInventory(orgId: string, envId: string, campaignId: string): Promise<string> {
  const path = `/integrations/access/v1/orgs/${encodeURIComponent(orgId)}/environments/${encodeURIComponent(envId)}/grant-inventory`;
  const response = await request(path, {
    ...CREDS,
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ campaign_id: campaignId }),
  });
  if (response.status === 401) throw new Error("Sign in to Sotto again to authorise this campaign.");
  if (response.status === 403 || response.status === 404 || response.status === 402) {
    throw new Error("An eligible organisation owner must authorise an opted-in environment.");
  }
  if (response.status === 409) throw new Error("Connect the organisation to Sotto Access and try again.");
  if (!response.ok) throw new Error("Could not authorise grant inventory. Try again.");
  const data = await readBody(() => response.json()) as { token?: string };
  if (typeof data.token !== "string" || !/^[A-Za-z0-9_-]{43}$/.test(data.token)) {
    throw new Error("Sotto returned an invalid inventory token. Try again.");
  }
  return data.token;
}
