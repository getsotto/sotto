import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import * as api from "../api";
import { PayerTransferInbox } from "../PayerTransferInbox";
import { PersonalTransferStart, SponsoredTransferStart } from "../PayerTransferStart";

vi.mock("../api", () => ({
  acceptPayerTransfer: vi.fn(),
  beginPayerTransfer: vi.fn(),
  createPayerTransferPaymentSetup: vi.fn(),
  fetchPayerTransfer: vi.fn(),
  fetchMembers: vi.fn(),
  fetchOrgs: vi.fn(),
  fetchPayerTransferCapabilities: vi.fn(),
  fetchPayerTransfers: vi.fn(),
  me: vi.fn(),
  quotePayerTransfer: vi.fn(),
  withdrawPayerTransfer: vi.fn(),
}));

const quote: api.PayerTransferQuote = {
  quoteId: "quote-1",
  quoteVersion: 1,
  quoteExpiresAtEpoch: 2_000_000_000,
  beneficiaryId: "beneficiary-1",
  counterpartyUserId: "admin-2",
  sourceKind: "personal",
  sourceOrganizationId: null,
  destinationKind: "sponsor",
  destinationOrganizationId: "org-b",
  offer: "standard_monthly",
  amountPence: 299,
  currency: "gbp",
  interval: "month",
  effectiveFrom: 2_000_000_500,
  creditPence: 0,
  founding: false,
};

function transfer(overrides: Partial<api.PayerTransfer> = {}): api.PayerTransfer {
  return {
    transferId: "transfer-1",
    beneficiaryId: "beneficiary-1",
    participantRole: "counterparty",
    sourceKind: "personal",
    sourceOrganizationId: null,
    destinationKind: "sponsor",
    destinationOrganizationId: "org-b",
    offer: "standard_monthly",
    amountPence: 299,
    currency: "gbp",
    interval: "month",
    effectiveFrom: 2_000_000_500,
    quoteExpiresAtEpoch: 2_000_000_000,
    consentExpiresAtEpoch: 2_000_604_800,
    personalPaymentSetupNeeded: false,
    state: "awaiting_consent",
    resultCode: null,
    ...overrides,
  };
}

function org(id: string, role = "member"): api.Org {
  return { id, encName: new Uint8Array(), role, encOrgKey: null };
}

function member(userId: string, role: string): api.Member {
  return { userId, role, publicKey: null };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.fetchPayerTransferCapabilities).mockResolvedValue({ available: true, setupAvailable: true });
  vi.mocked(api.fetchPayerTransfers).mockResolvedValue({ transfers: [], nextCursor: null });
  vi.mocked(api.fetchPayerTransfer).mockResolvedValue(transfer());
  vi.mocked(api.me).mockResolvedValue({ userId: "user-1" });
  vi.mocked(api.fetchOrgs).mockResolvedValue([org("org-a", "member"), org("org-b", "member")]);
  vi.mocked(api.fetchMembers).mockResolvedValue([member("admin-2", "owner")]);
  vi.mocked(api.quotePayerTransfer).mockResolvedValue(quote);
  vi.mocked(api.beginPayerTransfer).mockResolvedValue(transfer({ participantRole: "initiator" }));
  vi.mocked(api.acceptPayerTransfer).mockResolvedValue(transfer({ state: "pending" }));
  vi.mocked(api.withdrawPayerTransfer).mockResolvedValue(transfer({ state: "failed", resultCode: "consent_withdrawn" }));
});

afterEach(cleanup);

describe("payer transfer journeys", () => {
  describe.each(["personal", "sponsored"] as const)("%s quote server timing", (payer) => {
    const serverNow = Date.UTC(2030, 0, 1);

    beforeEach(() => {
      vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout", "performance"] });
      vi.mocked(api.quotePayerTransfer).mockImplementation(async () => ({
        ...quote,
        quoteExpiresAtEpoch: serverNow / 1000 + 900,
        quoteExpiresAtMonotonic: performance.now() + 1000,
        quoteExpiresAtWallClock: Date.now() + 1000,
      }));
    });

    afterEach(() => vi.useRealTimers());

    async function reviewQuote() {
      if (payer === "personal") {
        await act(async () => { render(<PersonalTransferStart />); });
        await act(async () => {
          fireEvent.change(screen.getByLabelText("Organisation"), { target: { value: "org-b" } });
        });
        fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
      } else {
        await act(async () => {
          render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
            seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
            effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
            standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
          }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
        });
        fireEvent.change(screen.getByLabelText("Sponsored member"), { target: { value: "beneficiary-1" } });
      }
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" })); });
    }

    it.each([-2, 2])("allows a fresh quote with the device clock %i hours out", async (hours) => {
      vi.setSystemTime(serverNow + hours * 60 * 60 * 1000);
      await reviewQuote();
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" })); });
      expect(api.beginPayerTransfer).toHaveBeenCalledOnce();
    });

    it("expires after elapsed time even when the device clock is behind", async () => {
      vi.setSystemTime(serverNow - 2 * 60 * 60 * 1000);
      await reviewQuote();
      expect(screen.getByRole("button", { name: "Send request for acceptance" })).toBeEnabled();
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
      expect(api.beginPayerTransfer).not.toHaveBeenCalled();
    });

    it("checks elapsed time again before submitting, even if the timer has not fired", async () => {
      vi.setSystemTime(serverNow - 2 * 60 * 60 * 1000);
      await reviewQuote();
      const send = screen.getByRole("button", { name: "Send request for acceptance" });
      const clock = vi.spyOn(performance, "now").mockReturnValue(1000);
      try {
        fireEvent.click(send);
        expect(api.beginPayerTransfer).not.toHaveBeenCalled();
        expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Send request for acceptance" })).not.toBeInTheDocument();
      } finally {
        clock.mockRestore();
      }
    });

    it("gives a replacement quote its own remaining lifetime", async () => {
      vi.setSystemTime(serverNow);
      await reviewQuote();
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      vi.mocked(api.quotePayerTransfer).mockResolvedValueOnce({
        ...quote, quoteId: "replacement", quoteExpiresAtMonotonic: performance.now() + 2000,
        quoteExpiresAtWallClock: Date.now() + 2000,
      });
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" })); });
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      expect(screen.getByRole("button", { name: "Send request for acceptance" })).toBeEnabled();
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
    });

    it("keeps a submitted quote and key for retry after its elapsed lifetime", async () => {
      vi.setSystemTime(serverNow);
      vi.mocked(api.beginPayerTransfer).mockRejectedValueOnce(new Error("server error (504)"));
      await reviewQuote();
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" })); });
      const firstRequest = vi.mocked(api.beginPayerTransfer).mock.calls[0][0];
      await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Retry sending request" })); });
      expect(api.beginPayerTransfer).toHaveBeenNthCalledWith(2, firstRequest);
      expect(api.quotePayerTransfer).toHaveBeenCalledOnce();
    });

    it("keeps a quote usable when the wall clock jumps backwards", async () => {
      vi.setSystemTime(serverNow);
      await reviewQuote();
      vi.setSystemTime(serverNow - 24 * 60 * 60 * 1000);
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" })); });
      expect(api.beginPayerTransfer).toHaveBeenCalledOnce();
    });

    it("expires after sleep when the monotonic clock stops advancing", async () => {
      vi.setSystemTime(serverNow);
      const lifetime = 15 * 60 * 1000;
      vi.mocked(api.quotePayerTransfer).mockResolvedValueOnce({
        ...quote,
        quoteExpiresAtMonotonic: performance.now() + lifetime,
        quoteExpiresAtWallClock: Date.now() + lifetime,
      });
      await reviewQuote();
      const clock = vi.spyOn(performance, "now").mockReturnValue(0);
      try {
        await act(async () => { await vi.advanceTimersByTimeAsync(20 * 60 * 1000); });
        expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Send request for acceptance" })).not.toBeInTheDocument();
        expect(api.beginPayerTransfer).not.toHaveBeenCalled();
      } finally {
        clock.mockRestore();
      }
    });

    it("blocks an old quote after a forward clock jump but allows a fresh quote", async () => {
      vi.setSystemTime(serverNow);
      await reviewQuote();
      vi.setSystemTime(serverNow + 24 * 60 * 60 * 1000);
      fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" }));
      expect(api.beginPayerTransfer).not.toHaveBeenCalled();
      expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Send request for acceptance" })).not.toBeInTheDocument();
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" })); });
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" })); });
      expect(api.beginPayerTransfer).toHaveBeenCalledOnce();
    });
  });

  it("hides the inbox and initiation when the server does not advertise the capability", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities).mockResolvedValue({ available: false, setupAvailable: false });
    const view = render(<><PayerTransferInbox /><PersonalTransferStart /></>);
    await waitFor(() => expect(api.fetchPayerTransferCapabilities).toHaveBeenCalled());
    expect(view.container).toBeEmptyDOMElement();
  });

  it("shows an error and offers retry when capability discovery fails, then loads transfers on success", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities)
      .mockRejectedValueOnce(new Error("server error (503)"))
      .mockResolvedValueOnce({ available: true, setupAvailable: true });
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer()],
      nextCursor: null,
    });

    render(<PayerTransferInbox />);

    expect(await screen.findByRole("heading", { name: "Payer transfers" })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable. Try again shortly.");
    const retry = screen.getByRole("button", { name: "Retry" });
    expect(retry).toBeEnabled();
    expect(api.fetchPayerTransfers).not.toHaveBeenCalled();

    fireEvent.click(retry);

    expect(await screen.findByRole("button", { name: "Refresh transfers" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
    expect(api.fetchPayerTransfers).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Incoming request")).toBeInTheDocument();
  });

  it("keeps recovery available after repeated capability discovery failures without starting transfers", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities)
      .mockRejectedValueOnce(new Error("Synthetic network error"))
      .mockRejectedValueOnce(new Error("server error (500)"));

    render(<PayerTransferInbox />);

    expect(await screen.findByRole("heading", { name: "Payer transfers" })).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable. Try again shortly.");
    expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable. Try again shortly.");
    expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();
    expect(api.fetchPayerTransfers).not.toHaveBeenCalled();
    expect(api.acceptPayerTransfer).not.toHaveBeenCalled();
    expect(api.withdrawPayerTransfer).not.toHaveBeenCalled();
  });

  it("prevents overlapping capability discovery retries while a retry is pending", async () => {
    const retry = deferred<api.PayerTransferCapabilities>();
    vi.mocked(api.fetchPayerTransferCapabilities)
      .mockRejectedValueOnce(new Error("Synthetic network error"))
      .mockReturnValueOnce(retry.promise);

    render(<PayerTransferInbox />);

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    const retryBtn = screen.getByRole("button", { name: "Retry" });
    fireEvent.click(retryBtn);

    const retrying = screen.getByRole("button", { name: "Retrying…" });
    expect(retrying).toBeDisabled();
    expect(retrying).toHaveAttribute("aria-busy", "true");
    expect(screen.getByText("Checking transfer availability…")).toBeInTheDocument();

    // Secondary click should be ignored
    fireEvent.click(retrying);
    expect(api.fetchPayerTransferCapabilities).toHaveBeenCalledTimes(2);

    await act(async () => {
      retry.resolve({ available: true, setupAvailable: true });
    });

    expect(await screen.findByRole("button", { name: "Refresh transfers" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("hides the inbox when discovery retry reports transfers unavailable", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities)
      .mockRejectedValueOnce(new Error("Synthetic network error"))
      .mockResolvedValueOnce({ available: false, setupAvailable: false });

    const view = render(<PayerTransferInbox />);

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    await waitFor(() => {
      expect(view.container).toBeEmptyDOMElement();
    });
    expect(api.fetchPayerTransfers).not.toHaveBeenCalled();
  });


  it("shows Declining while a decline request is in progress", async () => {
    let resolveDecline!: (value: api.PayerTransfer) => void;

    vi.mocked(api.withdrawPayerTransfer).mockReturnValue(
      new Promise((resolve) => {
        resolveDecline = resolve;
      }),
    );
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer()],
      nextCursor: null,
    });
    render(<PayerTransferInbox />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Decline request" }),
    );
    expect(api.withdrawPayerTransfer).toHaveBeenCalledWith("transfer-1");
    expect(
      screen.getByRole("button", { name: "Declining…" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Accepting…" }),
    ).not.toBeInTheDocument();
    await act(async () => {
      resolveDecline(
        transfer({
          state: "failed",
          resultCode: "consent_withdrawn",
        }),
      );
    });
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: "Declining…" }),
      ).not.toBeInTheDocument();
    });
  });

  
  it("clears the decline label after a failed request and successful recovery refresh", async () => {
    let rejectDecline!: (error: Error) => void;

    vi.mocked(api.withdrawPayerTransfer).mockReturnValue(
      new Promise((_, reject) => {
        rejectDecline = reject;
      }),
    );
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer()],
      nextCursor: null,
    });
    vi.mocked(api.fetchPayerTransfer).mockResolvedValue(
      transfer({ state: "awaiting_consent" }),
    );
    render(<PayerTransferInbox />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Decline request" }),
    );
    expect(
      screen.getByRole("button", { name: "Declining…" }),
    ).toBeInTheDocument();
    await act(async () => {
      rejectDecline(new Error("server error (503)"));
    });
    await waitFor(() => {
      expect(api.fetchPayerTransfer).toHaveBeenCalledWith("transfer-1");
      expect(screen.getByRole("button", { name: "Accept transfer request" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Decline request" })).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Declining…" })).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Accepting…" })).not.toBeInTheDocument();
    });
    expect(api.acceptPayerTransfer).not.toHaveBeenCalled();
  });


  it("shows Accepting while an acceptance request is in progress", async () => {
    let resolveAccept!: (value: api.PayerTransfer) => void;

    vi.mocked(api.acceptPayerTransfer).mockReturnValue(
      new Promise((resolve) => {
        resolveAccept = resolve;
      }),
    );
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer()],
      nextCursor: null,
    });
    render(<PayerTransferInbox />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Accept transfer request" }),
    );
    expect(api.acceptPayerTransfer).toHaveBeenCalledWith("transfer-1");
    expect(
      screen.getByRole("button", { name: "Accepting…" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Declining…" }),
    ).not.toBeInTheDocument();
    await act(async () => {
      resolveAccept(transfer({ state: "pending" }));
    });
    await waitFor(() => {
      expect(
        screen.queryByRole("button", { name: "Accepting…" }),
      ).not.toBeInTheDocument();
    });
  });


  it("lets the named counterparty accept an incoming invitation without claiming it is complete", async () => {
    vi.mocked(api.fetchPayerTransfers)
      .mockResolvedValueOnce({ transfers: [transfer()], nextCursor: null })
      .mockResolvedValue({ transfers: [transfer({ state: "pending" })], nextCursor: null });
    render(<PayerTransferInbox />);
    fireEvent.click(await screen.findByRole("button", { name: "Accept transfer request" }));
    expect(api.acceptPayerTransfer).toHaveBeenCalledWith("transfer-1");
    expect(await screen.findByText(/Accepted\. The billing change is being prepared/)).toBeInTheDocument();
  });

  it("loads older transfer pages using the server cursor", async () => {
    const older = transfer({ transferId: "transfer-older", participantRole: "initiator", state: "completed" });
    vi.mocked(api.fetchPayerTransfers)
      .mockResolvedValueOnce({ transfers: [transfer()], nextCursor: "transfer-1" })
      .mockResolvedValueOnce({ transfers: [older], nextCursor: null });
    render(<PayerTransferInbox />);
    expect(await screen.findByText("Incoming request")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Load older transfers" }));
    expect(await screen.findByText("Outgoing request")).toBeInTheDocument();
    expect(api.fetchPayerTransfers).toHaveBeenLastCalledWith("transfer-1");
    expect(screen.queryByRole("button", { name: "Load older transfers" })).not.toBeInTheDocument();
  });

  it("does not claim an empty inbox when the first list request fails", async () => {
    vi.mocked(api.fetchPayerTransfers)
      .mockRejectedValueOnce(new Error("server error (503)"))
      .mockRejectedValueOnce(new Error("server error (503)"))
      .mockResolvedValueOnce({ transfers: [], nextCursor: null })
      .mockResolvedValueOnce({ transfers: [transfer()], nextCursor: null });
    render(<PayerTransferInbox />);
    expect(await screen.findByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable");
    const refreshButton = screen.getByRole("button", { name: "Refresh transfers" });
    expect(refreshButton).toBeEnabled();
    expect(screen.queryByText("There are no payer transfer requests for this account.")).not.toBeInTheDocument();

    fireEvent.click(refreshButton);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(screen.queryByText("There are no payer transfer requests for this account.")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Refresh transfers" }));
    expect(await screen.findByText("There are no payer transfer requests for this account.")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Refresh transfers" }));
    expect(await screen.findByText("Incoming request")).toBeInTheDocument();
    expect(screen.queryByText("There are no payer transfer requests for this account.")).not.toBeInTheDocument();
  });

  it("keeps loaded requests visible when a later refresh fails", async () => {
    vi.mocked(api.fetchPayerTransfers)
      .mockResolvedValueOnce({ transfers: [transfer()], nextCursor: null })
      .mockRejectedValueOnce(new Error("server error (503)"));
    render(<PayerTransferInbox />);
    expect(await screen.findByText("Incoming request")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Refresh transfers" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable");
    expect(screen.getByText("Incoming request")).toBeInTheDocument();
    expect(screen.queryByText("There are no payer transfer requests for this account.")).not.toBeInTheDocument();
  });

  it("distinguishes response deadline times on the same date with explicit time and time zone", async () => {
    const morning = transfer({
      transferId: "morning",
      consentExpiresAtEpoch: Math.floor(Date.UTC(2035, 0, 2, 9, 0, 0) / 1000),
      effectiveFrom: Math.floor(Date.UTC(2035, 0, 10, 0, 0, 0) / 1000),
    });
    const evening = transfer({
      transferId: "evening",
      consentExpiresAtEpoch: Math.floor(Date.UTC(2035, 0, 2, 17, 0, 0) / 1000),
      effectiveFrom: Math.floor(Date.UTC(2035, 0, 10, 0, 0, 0) / 1000),
    });
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [morning, evening],
      nextCursor: null,
    });

    render(<PayerTransferInbox />);
    expect(await screen.findByText("Respond by 02/01/2035, 09:00 UTC.")).toBeInTheDocument();
    expect(screen.getByText("Respond by 02/01/2035, 17:00 UTC.")).toBeInTheDocument();
  });

  it("formats the response deadline when consent expiry precedes the renewal boundary", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [
        transfer({
          consentExpiresAtEpoch: Math.floor(Date.UTC(2035, 4, 15, 11, 30, 0) / 1000),
          effectiveFrom: Math.floor(Date.UTC(2035, 5, 1, 0, 0, 0) / 1000),
        }),
      ],
      nextCursor: null,
    });

    render(<PayerTransferInbox />);
    expect(await screen.findByText("Respond by 15/05/2035, 11:30 UTC.")).toBeInTheDocument();
    expect(screen.getByText(/renewal 01\/06\/2035\./)).toBeInTheDocument();
  });

  it("formats the response deadline when the renewal boundary precedes consent expiry", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [
        transfer({
          consentExpiresAtEpoch: Math.floor(Date.UTC(2035, 8, 20, 0, 0, 0) / 1000),
          effectiveFrom: Math.floor(Date.UTC(2035, 8, 10, 14, 45, 0) / 1000),
        }),
      ],
      nextCursor: null,
    });

    render(<PayerTransferInbox />);
    expect(await screen.findByText("Respond by 10/09/2035, 14:45 UTC.")).toBeInTheDocument();
    expect(screen.getByText(/renewal 10\/09\/2035\./)).toBeInTheDocument();
  });

  it("shows invitations as expired once their renewal boundary has passed", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer({ effectiveFrom: 1 })],
      nextCursor: null,
    });
    render(<PayerTransferInbox />);
    expect(await screen.findByText(/expired at the renewal boundary/i)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept transfer request" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Decline request" })).not.toBeInTheDocument();
  });

  it("expires an open invitation at its deadline without a refresh or click", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(2_000_000_000_000);
    try {
      vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
        transfers: [
          transfer({ transferId: "soon", consentExpiresAtEpoch: 2_000_000_001, effectiveFrom: 2_000_000_100 }),
          transfer({ transferId: "later", consentExpiresAtEpoch: 2_000_000_600, effectiveFrom: 2_000_000_700 }),
        ],
        nextCursor: null,
      });
      render(<PayerTransferInbox />);
      await act(async () => { await vi.advanceTimersByTimeAsync(0); });
      expect(screen.getAllByRole("button", { name: "Accept transfer request" })).toHaveLength(2);

      await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
      expect(screen.getAllByRole("button", { name: "Accept transfer request" })).toHaveLength(1);
      // The response deadline passed 99 seconds before renewal, so the copy must not blame renewal.
      expect(screen.getByText(/expired because its response deadline passed/i)).toBeInTheDocument();
      expect(screen.queryByText(/expired at the renewal boundary/i)).not.toBeInTheDocument();
      expect(api.fetchPayerTransfers).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("expires an open invitation at the renewal boundary when renewal comes first", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(2_000_000_000_000);
    try {
      vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
        transfers: [transfer({ consentExpiresAtEpoch: 2_000_000_600, effectiveFrom: 2_000_000_001 })],
        nextCursor: null,
      });
      render(<PayerTransferInbox />);
      await act(async () => { await vi.advanceTimersByTimeAsync(0); });
      expect(screen.getByRole("button", { name: "Accept transfer request" })).toBeInTheDocument();

      await act(async () => { await vi.advanceTimersByTimeAsync(1_000); });
      expect(screen.queryByRole("button", { name: "Accept transfer request" })).not.toBeInTheDocument();
      expect(screen.getByText(/expired at the renewal boundary/i)).toBeInTheDocument();
      expect(screen.queryByText(/response deadline passed/i)).not.toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("shows invitations loaded after their response deadline as expired without blaming renewal", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({
      transfers: [transfer({ consentExpiresAtEpoch: 1, effectiveFrom: 2 })],
      nextCursor: null,
    });
    render(<PayerTransferInbox />);
    expect(await screen.findByText(/expired because its response deadline passed/i)).toBeInTheDocument();
    expect(screen.queryByText(/expired at the renewal boundary/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept transfer request" })).not.toBeInTheDocument();
  });

  it("keeps personal payer invitations unaccepted until setup is available", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities).mockResolvedValue({ available: true, setupAvailable: false });
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({ transfers: [transfer({
      destinationKind: "personal",
      destinationOrganizationId: null,
    })], nextCursor: null });
    render(<PayerTransferInbox />);
    expect(await screen.findByText(/Personal payment setup is not available/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Accept transfer request" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Decline request" })).toBeInTheDocument();
  });

  it("lets an organisation member ask a known admin to take over personal billing", async () => {
    render(<PersonalTransferStart />);
    fireEvent.change(await screen.findByLabelText("Organisation"), { target: { value: "org-b" } });
    fireEvent.change(await screen.findByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    expect(await screen.findByText(/At renewal on/)).toHaveTextContent("£2.99 per month");
    fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" }));
    await waitFor(() => expect(api.quotePayerTransfer).toHaveBeenCalledWith({
      beneficiaryId: "user-1",
      counterpartyUserId: "admin-2",
      destinationKind: "sponsor",
      destinationOrganizationId: "org-b",
    }));
    await waitFor(() => expect(api.beginPayerTransfer).toHaveBeenCalledWith({ quote, idempotencyKey: expect.any(String) }));
    expect(await screen.findByText(/The other payer must accept it/)).toBeInTheDocument();
  });

  it("reuses the reviewed quote and request key after a temporary invitation failure", async () => {
    const first = deferred<api.PayerTransfer>();
    vi.mocked(api.beginPayerTransfer).mockReturnValueOnce(first.promise);
    render(<PersonalTransferStart />);
    fireEvent.change(await screen.findByLabelText("Organisation"), { target: { value: "org-b" } });
    await screen.findByRole("option", { name: "admin-2 · owner" });
    fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send request for acceptance" }));

    const sending = screen.getByRole("button", { name: "Sending request…" });
    expect(sending).toBeDisabled();
    fireEvent.click(sending);
    expect(api.beginPayerTransfer).toHaveBeenCalledOnce();

    await act(async () => first.reject(new Error("server error (503)")));
    expect(screen.getByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable");
    expect(screen.queryByText(/The other payer must accept it/)).not.toBeInTheDocument();
    expect(screen.getByText(/At renewal on/)).toHaveTextContent("£2.99 per month");
    expect(api.beginPayerTransfer).toHaveBeenCalledOnce();

    const retry = screen.getByRole("button", { name: "Retry sending request" });
    expect(retry).toBeEnabled();
    fireEvent.click(retry);
    expect(await screen.findByText(/The other payer must accept it/)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.quotePayerTransfer).toHaveBeenCalledOnce();
    const [failed, retried] = vi.mocked(api.beginPayerTransfer).mock.calls;
    expect(failed).toEqual([{ quote, idempotencyKey: expect.any(String) }]);
    expect(retried).toEqual(failed);
  });

  it("requires a fresh quote and request key after a conflict", async () => {
    const freshQuote = { ...quote, quoteId: "quote-2", amountPence: 399 };
    vi.mocked(api.quotePayerTransfer).mockResolvedValueOnce(quote).mockResolvedValueOnce(freshQuote);
    vi.mocked(api.beginPayerTransfer).mockRejectedValueOnce(new Error("server error (409)"));
    render(<PersonalTransferStart />);
    fireEvent.change(await screen.findByLabelText("Organisation"), { target: { value: "org-b" } });
    await screen.findByRole("option", { name: "admin-2 · owner" });
    fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    fireEvent.click(await screen.findByRole("button", { name: "Send request for acceptance" }));

    expect(await screen.findByRole("alert")).toHaveTextContent(/billing terms changed/i);
    expect(screen.queryByRole("button", { name: "Send request for acceptance" })).not.toBeInTheDocument();
    const review = screen.getByRole("button", { name: "Review payer transfer" });
    expect(review).toBeEnabled();
    fireEvent.click(review);
    expect(await screen.findByText(/At renewal on/)).toHaveTextContent("£3.99 per month");
    expect(api.beginPayerTransfer).toHaveBeenCalledOnce();

    fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" }));
    expect(await screen.findByText(/The other payer must accept it/)).toBeInTheDocument();
    const [[failed], [retried]] = vi.mocked(api.beginPayerTransfer).mock.calls;
    expect(failed.quote).toEqual(quote);
    expect(retried.quote).toEqual(freshQuote);
    expect(retried.idempotencyKey).not.toBe(failed.idempotencyKey);
  });

  it("shows a recoverable error when the initial organisation lookup fails", async () => {
    vi.mocked(api.fetchOrgs).mockRejectedValue(new Error("Synthetic network error"));
    render(<PersonalTransferStart />);
    expect(await screen.findByRole("alert")).toHaveTextContent(/organisations could not be loaded/i);
    expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();
    expect(screen.queryByLabelText("Organisation")).not.toBeInTheDocument();
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it("reloads initial data in place after a successful retry", async () => {
    const firstOrgs = deferred<api.Org[]>();
    vi.mocked(api.fetchOrgs).mockReturnValueOnce(firstOrgs.promise);
    render(<PersonalTransferStart />);
    await waitFor(() => expect(api.fetchPayerTransferCapabilities).toHaveBeenCalled());
    await act(async () => { firstOrgs.reject(new Error("Synthetic network error")); });
    expect(await screen.findByRole("alert")).toBeInTheDocument();

    const retryOrgs = deferred<api.Org[]>();
    vi.mocked(api.fetchOrgs).mockReturnValueOnce(retryOrgs.promise);
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    const retrying = await screen.findByRole("button", { name: "Retrying…" });
    expect(retrying).toBeDisabled();
    expect(screen.getByRole("status")).toHaveTextContent(/Loading organisations/i);
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();

    fireEvent.click(retrying);
    expect(api.fetchOrgs).toHaveBeenCalledTimes(2);

    await act(async () => { retryOrgs.resolve([org("org-b", "member")]); });
    expect(await screen.findByLabelText("Organisation")).toBeInTheDocument();
    expect(screen.getByRole("option", { name: /org-b/ })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it("keeps the personal transfer section recoverable after a repeated organisation failure", async () => {
    vi.mocked(api.fetchOrgs)
      .mockRejectedValueOnce(new Error("Synthetic network error"))
      .mockRejectedValueOnce(new Error("Synthetic network error"));
    render(<PersonalTransferStart />);
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(/organisations could not be loaded/i);
    expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();
    expect(screen.queryByLabelText("Organisation")).not.toBeInTheDocument();
  });

  it("still hides personal transfer start when the server reports transfers unavailable", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities).mockResolvedValue({ available: false, setupAvailable: false });
    const view = render(<PersonalTransferStart />);
    await waitFor(() => expect(api.fetchPayerTransferCapabilities).toHaveBeenCalled());
    expect(view.container).toBeEmptyDOMElement();
    expect(api.fetchOrgs).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
  });

  it("retries administrator loading for the selected organisation without starting a transfer", async () => {
    vi.mocked(api.fetchMembers).mockRejectedValueOnce(new Error("server error (503)"));
    render(<PersonalTransferStart />);

    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    expect(await screen.findByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable. Try again shortly.");
    expect(organisation).toHaveValue("org-b");
    expect(screen.getByLabelText("Other payer administrator")).toHaveValue("");
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();
    expect(api.fetchMembers).toHaveBeenCalledExactlyOnceWith("org-b");
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Retry loading administrators" }));

    expect(await screen.findByRole("option", { name: "admin-2 · owner" })).toBeInTheDocument();
    expect(api.fetchMembers).toHaveBeenCalledTimes(2);
    expect(api.fetchMembers).toHaveBeenLastCalledWith("org-b");
    expect(organisation).toHaveValue("org-b");
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry loading administrators" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();
    fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeEnabled();
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it("keeps administrator retry single-flight and clears the old error while loading", async () => {
    const first = deferred<api.Member[]>();
    const retry = deferred<api.Member[]>();
    vi.mocked(api.fetchMembers)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(retry.promise);
    render(<PersonalTransferStart />);
    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    expect(screen.getByRole("button", { name: "Loading administrators…" })).toBeDisabled();
    expect(organisation).toBeDisabled();
    expect(screen.getByLabelText("Other payer administrator")).toBeDisabled();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();

    await act(async () => first.reject(new Error("server error (503)")));
    const retryButton = screen.getByRole("button", { name: "Retry loading administrators" });
    expect(retryButton).toBeEnabled();
    act(() => {
      fireEvent.click(retryButton);
      fireEvent.click(retryButton);
    });

    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    const loading = screen.getByRole("button", { name: "Loading administrators…" });
    expect(loading).toBeDisabled();
    expect(organisation).toBeDisabled();
    expect(organisation).toHaveValue("org-b");
    expect(screen.getByLabelText("Other payer administrator")).toBeDisabled();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();
    fireEvent.click(loading);
    expect(api.fetchMembers).toHaveBeenCalledTimes(2);
    expect(api.fetchMembers).toHaveBeenLastCalledWith("org-b");

    await act(async () => retry.resolve([member("admin-2", "owner")]));
    expect(screen.getByRole("option", { name: "admin-2 · owner" })).toBeInTheDocument();
    expect(organisation).toBeEnabled();
    expect(screen.getByLabelText("Other payer administrator")).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Loading administrators…" })).not.toBeInTheDocument();
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it("restores retry after another administrator failure and can recover on the next attempt", async () => {
    const first = deferred<api.Member[]>();
    const retry = deferred<api.Member[]>();
    vi.mocked(api.fetchMembers)
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(retry.promise);
    render(<PersonalTransferStart />);
    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    await act(async () => first.reject(new Error("server error (503)")));
    fireEvent.click(screen.getByRole("button", { name: "Retry loading administrators" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();

    await act(async () => retry.reject(new Error("server error (403)")));
    expect(screen.getByRole("alert")).toHaveTextContent("You do not have authority for this payer change.");
    expect(screen.getByRole("button", { name: "Retry loading administrators" })).toBeEnabled();
    expect(organisation).toHaveValue("org-b");
    expect(organisation).toBeEnabled();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "Retry loading administrators" }));
    expect(await screen.findByRole("option", { name: "admin-2 · owner" })).toBeInTheDocument();
    expect(api.fetchMembers).toHaveBeenCalledTimes(3);
    expect(vi.mocked(api.fetchMembers).mock.calls).toEqual([["org-b"], ["org-b"], ["org-b"]]);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry loading administrators" })).not.toBeInTheDocument();
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it.each(["initial load", "retry"] as const)("treats an empty administrator %s as successful", async (phase) => {
    const request = deferred<api.Member[]>();
    if (phase === "retry") {
      vi.mocked(api.fetchMembers).mockRejectedValueOnce(new Error("server error (503)"));
    }
    vi.mocked(api.fetchMembers).mockReturnValueOnce(request.promise);
    render(<PersonalTransferStart />);
    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    if (phase === "retry") {
      fireEvent.click(await screen.findByRole("button", { name: "Retry loading administrators" }));
    }
    await act(async () => request.resolve([]));

    expect(organisation).toHaveValue("org-b");
    expect(organisation).toBeEnabled();
    expect(screen.getByLabelText("Other payer administrator")).toHaveDisplayValue("Choose an organisation owner or admin");
    expect(screen.queryByRole("option", { name: "admin-2 · owner" })).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry loading administrators" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Loading administrators…" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();
    expect(api.fetchMembers).toHaveBeenCalledTimes(phase === "retry" ? 2 : 1);
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it.each(["org-a", ""])("clears failed administrator recovery when selecting %j", async (nextOrganisation) => {
    const next = deferred<api.Member[]>();
    vi.mocked(api.fetchMembers)
      .mockRejectedValueOnce(new Error("server error (503)"))
      .mockReturnValueOnce(next.promise);
    render(<PersonalTransferStart />);
    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    expect(await screen.findByRole("button", { name: "Retry loading administrators" })).toBeEnabled();

    fireEvent.change(organisation, { target: { value: nextOrganisation } });
    expect(organisation).toHaveValue(nextOrganisation);
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry loading administrators" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeDisabled();
    if (nextOrganisation === "") {
      expect(api.fetchMembers).toHaveBeenCalledTimes(1);
      expect(screen.queryByLabelText("Other payer administrator")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Loading administrators…" })).not.toBeInTheDocument();
    } else {
      expect(api.fetchMembers).toHaveBeenCalledTimes(2);
      expect(api.fetchMembers).toHaveBeenLastCalledWith("org-a");
      expect(screen.getByRole("button", { name: "Loading administrators…" })).toBeDisabled();
      await act(async () => next.resolve([member("admin-a", "admin")]));
      expect(screen.getByRole("option", { name: "admin-a · admin" })).toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(organisation).toBeEnabled();
    }
    expect(api.quotePayerTransfer).not.toHaveBeenCalled();
    expect(api.beginPayerTransfer).not.toHaveBeenCalled();
  });

  it.each(["quote", "submission"] as const)("does not offer administrator retry after a %s error", async (failure) => {
    const operation = failure === "quote" ? api.quotePayerTransfer : api.beginPayerTransfer;
    vi.mocked(operation).mockRejectedValueOnce(new Error("server error (503)"));
    render(<PersonalTransferStart />);
    const organisation = await screen.findByLabelText("Organisation");
    fireEvent.change(organisation, { target: { value: "org-b" } });
    await screen.findByRole("option", { name: "admin-2 · owner" });
    fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    if (failure === "submission") {
      await screen.findByText(/At renewal on/);
      fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" }));
    }

    expect(await screen.findByRole("alert")).toHaveTextContent("The transfer service is temporarily unavailable. Try again shortly.");
    expect(screen.queryByRole("button", { name: "Retry loading administrators" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Loading administrators…" })).not.toBeInTheDocument();
    expect(organisation).toHaveValue("org-b");
    expect(screen.getByLabelText("Other payer administrator")).toHaveValue("admin-2");
    expect(api.fetchMembers).toHaveBeenCalledExactlyOnceWith("org-b");
    expect(screen.getByRole("button", { name: failure === "quote" ? "Review payer transfer" : "Retry sending request" })).toBeEnabled();
  });

  it("does not claim a second payer must accept when the caller can authorise both sides", async () => {
    vi.mocked(api.fetchOrgs).mockResolvedValue([org("org-b", "admin")]);
    vi.mocked(api.fetchMembers).mockResolvedValue([member("user-1", "owner")]);
    vi.mocked(api.quotePayerTransfer).mockResolvedValue({ ...quote, counterpartyUserId: "user-1" });
    vi.mocked(api.beginPayerTransfer).mockResolvedValue(transfer({
      participantRole: "initiator",
      state: "pending",
    }));
    render(<PersonalTransferStart />);
    fireEvent.change(await screen.findByLabelText("Organisation"), { target: { value: "org-b" } });
    fireEvent.change(await screen.findByLabelText("Other payer administrator"), { target: { value: "user-1" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    await screen.findByText(/At renewal on/);
    fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" }));
    expect(await screen.findByText(/Transfer started\. Billing will change only after/)).toBeInTheDocument();
    expect(screen.queryByText(/other payer must accept/)).not.toBeInTheDocument();
  });

  it("lets a sponsor admin invite the beneficiary to take over personally", async () => {
    render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
      seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
      effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
      standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
    }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
    fireEvent.change(await screen.findByLabelText("Sponsored member"), { target: { value: "beneficiary-1" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    await screen.findByText(/At renewal on/);
    expect(api.quotePayerTransfer).toHaveBeenCalledWith({
      beneficiaryId: "beneficiary-1",
      counterpartyUserId: "beneficiary-1",
      destinationKind: "personal",
      destinationOrganizationId: undefined,
    });
  });

  it.each(["personal", "sponsored"] as const)(
    "requires fresh terms before sending an expired %s quote",
    async (payer) => {
      vi.useFakeTimers();
      const expiry = quote.quoteExpiresAtEpoch * 1000;
      vi.setSystemTime(expiry - 1000);
      try {
        const expiredQuote = { ...quote, quoteId: "expired", quoteExpiresAtEpoch: quote.quoteExpiresAtEpoch - 1 };
        const freshQuote = { ...quote, quoteId: "fresh", quoteExpiresAtEpoch: quote.quoteExpiresAtEpoch + 60 };
        vi.mocked(api.quotePayerTransfer)
          .mockResolvedValueOnce(expiredQuote)
          .mockResolvedValueOnce(quote)
          .mockResolvedValueOnce(freshQuote);
        const invitation = deferred<api.PayerTransfer>();
        vi.mocked(api.beginPayerTransfer).mockReturnValueOnce(invitation.promise);

        if (payer === "personal") {
          await act(async () => { render(<PersonalTransferStart />); });
          await act(async () => {
            fireEvent.change(screen.getByLabelText("Organisation"), { target: { value: "org-b" } });
          });
          fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
        } else {
          await act(async () => {
            render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
              seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
              effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
              standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
            }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
          });
          fireEvent.change(screen.getByLabelText("Sponsored member"), { target: { value: "beneficiary-1" } });
        }
        const review = async () => {
          const button = screen.getByRole("button", { name: "Review payer transfer" });
          expect(button).toBeEnabled();
          await act(async () => { fireEvent.click(button); });
        };
        const send = () => screen.getByRole("button", { name: "Send request for acceptance" });
        const expectExpired = () => {
          expect(screen.getByRole("status")).toHaveTextContent("This quote has expired.");
          expect(screen.queryByRole("button", { name: "Send request for acceptance" })).not.toBeInTheDocument();
          expect(api.beginPayerTransfer).not.toHaveBeenCalled();
        };
        await review();
        expectExpired();

        await review();
        const sendBeforeTimer = send();
        vi.setSystemTime(expiry);
        fireEvent.click(sendBeforeTimer);
        expect(api.beginPayerTransfer).not.toHaveBeenCalled();
        await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
        expectExpired();

        await review();
        expect(api.beginPayerTransfer).not.toHaveBeenCalled();
        const [first, second, third] = vi.mocked(api.quotePayerTransfer).mock.calls;
        expect(second).toEqual(first);
        expect(third).toEqual(first);
        fireEvent.click(send());
        expect(api.beginPayerTransfer).toHaveBeenCalledExactlyOnceWith({
          quote: freshQuote, idempotencyKey: expect.any(String),
        });
        await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
        expect(screen.getByRole("button", { name: "Sending request…" })).toBeDisabled();
        expect(screen.queryByText(/This quote has expired/)).not.toBeInTheDocument();
        await act(async () => { invitation.resolve(transfer()); });
        expect(screen.getByRole("status")).toHaveTextContent("Transfer request sent.");
      } finally {
        vi.useRealTimers();
      }
    },
  );

  it.each([
    ["personal", "before", "success"], ["personal", "after", "success"],
    ["sponsored", "before", "success"], ["sponsored", "after", "success"],
    ["personal", "before", "conflict"], ["personal", "after", "conflict"],
    ["sponsored", "before", "conflict"], ["sponsored", "after", "conflict"],
  ] as const)("retries the same %s request when its response is lost %s quote expiry until %s", async (payer, failureTime, result) => {
    vi.useFakeTimers();
    const expiry = quote.quoteExpiresAtEpoch * 1000;
    vi.setSystemTime(expiry - 1000);
    try {
      const invitation = deferred<api.PayerTransfer>();
      vi.mocked(api.beginPayerTransfer)
        .mockReturnValueOnce(invitation.promise)
        .mockRejectedValueOnce(new Error("server error (504)"));
      if (result === "conflict") vi.mocked(api.beginPayerTransfer).mockRejectedValueOnce(new Error("server error (409)"));
      if (payer === "personal") {
        await act(async () => { render(<PersonalTransferStart />); });
        await act(async () => {
          fireEvent.change(screen.getByLabelText("Organisation"), { target: { value: "org-b" } });
        });
        fireEvent.change(screen.getByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
      } else {
        await act(async () => {
          render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
            seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
            effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
            standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
          }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
        });
        fireEvent.change(screen.getByLabelText("Sponsored member"), { target: { value: "beneficiary-1" } });
      }
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" })); });
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Send request for acceptance" })); });
      const firstRequest = vi.mocked(api.beginPayerTransfer).mock.calls[0][0];
      expect(firstRequest).toEqual({ quote, idempotencyKey: expect.any(String) });
      if (failureTime === "after") {
        await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      }
      await act(async () => { invitation.reject(new Error("server error (504)")); });
      if (failureTime === "before") {
        await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
      }
      expect(screen.queryByText(/This quote has expired/)).not.toBeInTheDocument();
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Retry sending request" })); });
      expect(api.beginPayerTransfer).toHaveBeenNthCalledWith(2, firstRequest);
      expect(api.quotePayerTransfer).toHaveBeenCalledTimes(1);
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Retry sending request" })); });
      expect(api.beginPayerTransfer).toHaveBeenNthCalledWith(3, firstRequest);
      expect(screen.queryByRole("button", { name: "Retry sending request" })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Review payer transfer" })).toBeEnabled();
      if (result === "success") expect(screen.getByRole("status")).toHaveTextContent("Transfer request sent.");

      vi.mocked(api.quotePayerTransfer).mockResolvedValueOnce({ ...quote, quoteId: "fresh", quoteExpiresAtEpoch: quote.quoteExpiresAtEpoch + 60 });
      await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" })); });
      expect(screen.getByRole("button", { name: "Send request for acceptance" })).toBeEnabled();
      await act(async () => { await vi.advanceTimersByTimeAsync(60_000); });
      expect(screen.getByText(/This quote has expired/)).toBeInTheDocument();
      expect(api.beginPayerTransfer).toHaveBeenCalledTimes(3);
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not offer a personal destination when its setup capability is disabled", async () => {
    vi.mocked(api.fetchPayerTransferCapabilities).mockResolvedValue({ available: true, setupAvailable: false });
    render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
      seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
      effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
      standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
    }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
    const destination = await screen.findByLabelText("New payer") as HTMLSelectElement;
    expect(destination.value).toBe("sponsor");
    expect(screen.getByRole("option", { name: "Member pays personally (not available yet)" })).toBeDisabled();
  });

  it("quotes a sponsor to sponsor transfer with the destination organisation's known admin", async () => {
    render(<SponsoredTransferStart sourceOrganizationId="org-a" seats={[{
      seatId: "seat-1", beneficiaryId: "beneficiary-1", offer: "standard_monthly",
      effectiveFrom: 1, effectiveUntil: null, state: "active", foundingPriceEndEpoch: null,
      standardRenewalAmountPence: null, foundingTransitionStatus: null, foundingTransitionReason: null,
    }]} organisations={[org("org-a", "admin"), org("org-b", "admin")]} />);
    fireEvent.change(await screen.findByLabelText("Sponsored member"), { target: { value: "beneficiary-1" } });
    fireEvent.change(screen.getByLabelText("New payer"), { target: { value: "sponsor" } });
    fireEvent.change(screen.getByLabelText("Destination organisation"), { target: { value: "org-b" } });
    fireEvent.change(await screen.findByLabelText("Other payer administrator"), { target: { value: "admin-2" } });
    fireEvent.click(screen.getByRole("button", { name: "Review payer transfer" }));
    await screen.findByText(/At renewal on/);
    expect(api.quotePayerTransfer).toHaveBeenCalledWith({
      beneficiaryId: "beneficiary-1",
      counterpartyUserId: "admin-2",
      destinationKind: "sponsor",
      destinationOrganizationId: "org-b",
    });
  });

  it("shows personal setup only while the beneficiary still needs it and setup is available", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({ transfers: [transfer({
      state: "pending",
      destinationKind: "personal",
      destinationOrganizationId: null,
      beneficiaryId: "user-1",
      personalPaymentSetupNeeded: true,
    })], nextCursor: null });
    vi.mocked(api.createPayerTransferPaymentSetup).mockResolvedValue({ checkoutUrl: null });
    render(<PayerTransferInbox />);
    fireEvent.click(await screen.findByRole("button", { name: "Set up payment method" }));
    expect(api.createPayerTransferPaymentSetup).toHaveBeenCalledWith("transfer-1");
    expect(await screen.findByText(/Payment method setup is pending/)).toBeInTheDocument();
  });

  it("keeps manual-review transfers parked without customer resume actions", async () => {
    vi.mocked(api.fetchPayerTransfers).mockResolvedValue({ transfers: [transfer({ state: "unknown" })], nextCursor: null });
    render(<PayerTransferInbox />);
    expect(await screen.findByText(/needs support review/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /resume|accept|withdraw/i })).not.toBeInTheDocument();
  });
});
