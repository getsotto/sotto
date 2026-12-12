import "@testing-library/jest-dom/vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import * as api from "../api";
import { CloudContactSettings } from "../CloudContactSettings";

vi.mock("../api", () => ({
  confirmCloudContactVerification: vi.fn(),
  fetchCloudContactStatus: vi.fn(),
  revokeCloudContact: vi.fn(),
  startCloudContactVerification: vi.fn(),
  UnsupportedCloudContactError: class UnsupportedCloudContactError extends Error {
    constructor() {
      super("Email contact settings require a newer Sotto server version.");
    }
  },
}));

const emptyStatus: api.CloudContactStatus = {
  email: null,
  latestDelivery: null,
  pendingExpiresAtEpoch: null,
  enrolmentAvailable: true,
};

const acknowledgement = "If this address can be used, a verification message will arrive shortly.";
const requesting = "Requesting verification link…";

function deliveryStatus(state: api.CloudEmailDeliveryState): api.CloudContactStatus {
  return {
    ...emptyStatus,
    latestDelivery: { state, updatedAtEpoch: 1_800_000_000 },
  };
}

function deferred() {
  let resolve!: () => void;
  let reject!: (cause: unknown) => void;
  const promise = new Promise<void>((onResolve, onReject) => {
    resolve = onResolve;
    reject = onReject;
  });
  return { promise, resolve, reject };
}

async function enterAddress(address: string) {
  fireEvent.change(await screen.findByLabelText("Email address"), { target: { value: address } });
}

function sendLink() {
  fireEvent.click(screen.getByRole("button", { name: "Send verification link" }));
}

function verificationCalls() {
  return vi.mocked(api.startCloudContactVerification).mock.calls;
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(emptyStatus);
  window.history.replaceState(null, "", "/cloud");
});

afterEach(() => {
  cleanup();
  window.history.replaceState(null, "", "/cloud");
});

describe("CloudContactSettings", () => {
  it("asks for a verification link without disclosing whether the address is usable", async () => {
    render(<CloudContactSettings />);
    fireEvent.change(await screen.findByLabelText("Email address"), {
      target: { value: "person@example.test" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Send verification link" }));

    expect(await screen.findByRole("status")).toHaveTextContent(
      "If this address can be used, a verification message will arrive shortly.",
    );
    expect(api.startCloudContactVerification).toHaveBeenCalledWith(
      "person@example.test",
      expect.any(String),
    );
  });

  it("disables the controls and ignores repeated activation while a verification request is pending", async () => {
    const request = deferred();
    const refresh = deferred();
    vi.mocked(api.startCloudContactVerification).mockReturnValue(request.promise);
    vi.mocked(api.fetchCloudContactStatus)
      .mockResolvedValueOnce(emptyStatus)
      .mockReturnValueOnce(refresh.promise.then(() => emptyStatus));
    render(<CloudContactSettings />);
    await enterAddress("person@example.test");
    expect(screen.queryByText(requesting)).not.toBeInTheDocument();
    sendLink();

    const input = screen.getByLabelText("Email address");
    const button = screen.getByRole("button", { name: "Send verification link" });
    expect(input).toBeDisabled();
    expect(button).toBeDisabled();
    expect(screen.getByText(requesting).closest('[aria-live="polite"]')).toBeInTheDocument();
    fireEvent.click(button);
    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();

    request.resolve();
    await waitFor(() => expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2));
    expect(screen.getByText(requesting)).toBeInTheDocument();
    expect(screen.queryByText(acknowledgement)).not.toBeInTheDocument();
    expect(input).toBeDisabled();
    refresh.resolve();
    expect(await screen.findByText(acknowledgement)).toBeInTheDocument();
    expect(screen.queryByText(requesting)).not.toBeInTheDocument();
    expect(input).toBeEnabled();
    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();
  });

  it("shows a failed verification request without retrying it, keeping the address and re-enabling the controls", async () => {
    const request = deferred();
    vi.mocked(api.startCloudContactVerification).mockReturnValue(request.promise);
    render(<CloudContactSettings />);
    await enterAddress("person@example.test");
    sendLink();

    request.reject(new Error("verification service unavailable"));

    expect(await screen.findByRole("alert")).toHaveTextContent("verification service unavailable");
    expect(screen.getByLabelText("Email address")).toHaveValue("person@example.test");
    expect(screen.getByLabelText("Email address")).toBeEnabled();
    expect(screen.getByRole("button", { name: "Send verification link" })).toBeEnabled();
    expect(screen.queryByText(acknowledgement)).not.toBeInTheDocument();
    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();
  });

  it("retries an unchanged address with the same request key and clears the form once it succeeds", async () => {
    vi.mocked(api.startCloudContactVerification)
      .mockRejectedValueOnce(new Error("verification service unavailable"))
      .mockResolvedValueOnce(undefined);
    render(<CloudContactSettings />);
    await enterAddress("person@example.test");
    sendLink();
    expect(await screen.findByRole("alert")).toHaveTextContent("verification service unavailable");

    sendLink();

    expect(await screen.findByText(acknowledgement)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Email address")).toHaveValue("");
    const [failed, retried] = verificationCalls();
    expect(retried).toEqual(failed);
    expect(failed).toEqual(["person@example.test", expect.any(String)]);
  });

  it("sends a changed address with a new request key after a failed attempt", async () => {
    vi.mocked(api.startCloudContactVerification)
      .mockRejectedValueOnce(new Error("verification service unavailable"))
      .mockResolvedValueOnce(undefined);
    render(<CloudContactSettings />);
    await enterAddress("person@example.test");
    sendLink();
    expect(await screen.findByRole("alert")).toBeInTheDocument();

    await enterAddress("other@example.test");
    sendLink();

    expect(await screen.findByText(acknowledgement)).toBeInTheDocument();
    const [failed, retried] = verificationCalls();
    expect(failed[0]).toBe("person@example.test");
    expect(retried[0]).toBe("other@example.test");
    expect(retried[1]).not.toBe(failed[1]);
  });

  it("uses a fresh request key for a later submission after a successful request", async () => {
    vi.mocked(api.startCloudContactVerification).mockResolvedValue(undefined);
    render(<CloudContactSettings />);
    await enterAddress("person@example.test");
    sendLink();
    expect(await screen.findByText(acknowledgement)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByLabelText("Email address")).toBeEnabled());

    await enterAddress("person@example.test");
    sendLink();

    await waitFor(() => expect(api.startCloudContactVerification).toHaveBeenCalledTimes(2));
    const [first, second] = verificationCalls();
    expect(second[0]).toBe("person@example.test");
    expect(second[1]).not.toBe(first[1]);
  });

  it("removes the callback token from browser history before posting it", async () => {
    const token = "a".repeat(64);
    window.history.replaceState(null, "", `/cloud#contact_token=${token}`);
    vi.mocked(api.confirmCloudContactVerification).mockResolvedValue(true);

    render(<CloudContactSettings />);

    await waitFor(() => expect(api.confirmCloudContactVerification).toHaveBeenCalledWith(token));
    expect(window.location.hash).toBe("");
    expect(window.location.href).not.toContain(token);
    expect(await screen.findByRole("status")).toHaveTextContent("Email address verified.");
  });

  it("loads contact status after confirmation without a stale request racing it", async () => {
    let resolveConfirmation!: (verified: boolean) => void;
    vi.mocked(api.confirmCloudContactVerification).mockReturnValue(new Promise((resolve) => {
      resolveConfirmation = resolve;
    }));
    const verifiedStatus: api.CloudContactStatus = {
      email: {
        contactId: "contact-verified",
        maskedDestination: "p***@example.test",
        verifiedAtEpoch: 1_800_000_000,
      },
      latestDelivery: null,
      pendingExpiresAtEpoch: null,
      enrolmentAvailable: true,
    };
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(verifiedStatus);
    window.history.replaceState(null, "", `/cloud#contact_token=${"b".repeat(64)}`);

    render(<CloudContactSettings />);

    expect(api.fetchCloudContactStatus).not.toHaveBeenCalled();
    expect(screen.queryByText(requesting)).not.toBeInTheDocument();
    resolveConfirmation(true);

    expect(await screen.findByText("p***@example.test")).toBeInTheDocument();
    expect(api.fetchCloudContactStatus).toHaveBeenCalledOnce();
  });

  it.each([
    { error: null, feedback: "This verification link is invalid or has expired.", role: "status" },
    { error: new Error("verification unavailable"), feedback: "verification unavailable", role: "alert" },
  ])("recovers the form after confirmation: $feedback", async ({ error, feedback, role }) => {
    window.history.replaceState(null, "", `/cloud#contact_token=${"c".repeat(64)}`);
    vi.mocked(api.confirmCloudContactVerification).mockImplementation(async () => {
      expect(window.location.hash).toBe("");
      if (error) throw error;
      return false;
    });

    render(<CloudContactSettings />);

    expect(await screen.findByText(feedback)).toHaveAttribute("role", role);
    expect(screen.queryByText("Email address verified.")).not.toBeInTheDocument();
    expect(screen.getByText("No verified email contact is set.")).toBeInTheDocument();
    expect(api.fetchCloudContactStatus).toHaveBeenCalledOnce();
    expect(api.confirmCloudContactVerification).toHaveBeenCalledOnce();
    expect(window.location.hash).toBe("");
    expect(screen.getByLabelText("Email address")).toBeEnabled();
    await enterAddress("person@example.test");
    expect(screen.getByRole("button", { name: "Send verification link" })).toBeEnabled();
    expect(api.startCloudContactVerification).not.toHaveBeenCalled();
  });

  it("shows compatibility feedback when the server cannot confirm the link", async () => {
    const feedback = "Email contact settings require a newer Sotto server version.";
    window.history.replaceState(null, "", `/cloud#contact_token=${"d".repeat(64)}`);
    vi.mocked(api.confirmCloudContactVerification).mockImplementation(async () => {
      expect(window.location.hash).toBe("");
      throw new api.UnsupportedCloudContactError();
    });
    vi.mocked(api.fetchCloudContactStatus).mockRejectedValue(
      Object.assign(new api.UnsupportedCloudContactError(), { message: "synthetic server diagnostic" }),
    );

    render(<CloudContactSettings />);

    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(feedback));
    expect(screen.queryByText("synthetic server diagnostic")).not.toBeInTheDocument();
    expect(screen.queryByText("Checking contact settings…")).not.toBeInTheDocument();
    expect(screen.queryByText("Email address verified.")).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    expect(api.fetchCloudContactStatus).toHaveBeenCalledOnce();
    expect(api.confirmCloudContactVerification).toHaveBeenCalledOnce();
    expect(window.location.hash).toBe("");
  });

  it("does not leave a failed initial status request looking like it is still loading", async () => {
    vi.mocked(api.fetchCloudContactStatus).mockRejectedValue(new Error("network unavailable"));

    render(<CloudContactSettings />);

    expect(await screen.findByText("Contact settings could not be loaded.")).toBeInTheDocument();
    expect(screen.queryByText("Checking contact settings…")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeInTheDocument();
  });

  it("can revoke an existing verified contact", async () => {
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue({
      email: {
        contactId: "contact-1",
        maskedDestination: "p***@example.test",
        verifiedAtEpoch: 1_800_000_000,
      },
      latestDelivery: null,
      pendingExpiresAtEpoch: null,
      enrolmentAvailable: true,
    });
    render(<CloudContactSettings />);
    fireEvent.click(await screen.findByRole("button", { name: "Remove verified email" }));
    await waitFor(() => expect(api.revokeCloudContact).toHaveBeenCalledOnce());
  });

  describe("removing a verified contact", () => {
    const verifiedStatus: api.CloudContactStatus = {
      email: {
        contactId: "contact-1",
        maskedDestination: "p***@example.test",
        verifiedAtEpoch: 1_800_000_000,
      },
      latestDelivery: null,
      pendingExpiresAtEpoch: null,
      enrolmentAvailable: true,
    };

    function deferred<T>() {
      let resolve!: (value: T) => void;
      let reject!: (reason: unknown) => void;
      const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
      });
      return { promise, resolve, reject };
    }

    async function renderVerified() {
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(verifiedStatus);
      render(<CloudContactSettings />);
      await screen.findByText("p***@example.test");
      return screen.getByRole("button", { name: "Remove verified email" });
    }

    it("disables removal while the request is pending and does not delete twice", async () => {
      const remove = await renderVerified();
      const pending = deferred<void>();
      vi.mocked(api.revokeCloudContact).mockReturnValueOnce(pending.promise);

      fireEvent.click(remove);
      await waitFor(() => expect(remove).toBeDisabled());
      expect(screen.queryByText(requesting)).not.toBeInTheDocument();
      fireEvent.click(remove);
      fireEvent.click(remove);

      expect(api.revokeCloudContact).toHaveBeenCalledTimes(1);

      vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(emptyStatus);
      pending.resolve();
      expect(await screen.findByText("No verified email contact is set.")).toBeInTheDocument();
      expect(api.revokeCloudContact).toHaveBeenCalledTimes(1);
    });

    it("keeps the contact and offers removal again after a failed request", async () => {
      const remove = await renderVerified();
      vi.mocked(api.revokeCloudContact).mockRejectedValueOnce(new Error("removal unavailable"));

      fireEvent.click(remove);

      expect(await screen.findByRole("alert")).toHaveTextContent("removal unavailable");
      expect(screen.getByText("p***@example.test")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Remove verified email" })).toBeEnabled();
      expect(screen.queryByText("Lifecycle email contact removed.")).not.toBeInTheDocument();
      expect(api.revokeCloudContact).toHaveBeenCalledTimes(1);
      // A failed removal must not refresh the status on its own: the contact is unchanged.
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(1);
    });

    it("recovers after an explicit retry and shows the refreshed empty state", async () => {
      const remove = await renderVerified();
      vi.mocked(api.revokeCloudContact).mockRejectedValueOnce(new Error("removal unavailable"));
      fireEvent.click(remove);
      await screen.findByRole("alert");

      vi.mocked(api.revokeCloudContact).mockResolvedValueOnce(undefined);
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(emptyStatus);
      fireEvent.click(screen.getByRole("button", { name: "Remove verified email" }));

      expect(await screen.findByText("No verified email contact is set.")).toBeInTheDocument();
      expect(screen.getByText("Lifecycle email contact removed.")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(screen.queryByText("p***@example.test")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Remove verified email" })).not.toBeInTheDocument();
      expect(api.revokeCloudContact).toHaveBeenCalledTimes(2);
    });

    it("recovers from a failed status refresh after removal without deleting again", async () => {
      const remove = await renderVerified();
      vi.mocked(api.revokeCloudContact).mockResolvedValueOnce(undefined);
      vi.mocked(api.fetchCloudContactStatus).mockRejectedValueOnce(new Error("status unavailable"));

      fireEvent.click(remove);

      expect(await screen.findByRole("alert")).toHaveTextContent("status unavailable");
      expect(screen.getByText("Contact settings could not be loaded.")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();
      expect(api.revokeCloudContact).toHaveBeenCalledTimes(1);

      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce(emptyStatus);
      fireEvent.click(screen.getByRole("button", { name: "Retry" }));

      expect(await screen.findByText("No verified email contact is set.")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(screen.queryByText("p***@example.test")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Remove verified email" })).not.toBeInTheDocument();
      expect(api.revokeCloudContact).toHaveBeenCalledTimes(1);
    });
  });

  describe("retrying a failed status load", () => {
    function deferred<T>() {
      let resolve!: (value: T) => void;
      let reject!: (reason: unknown) => void;
      const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
      });
      return { promise, resolve, reject };
    }

    async function renderFailedLoad() {
      vi.mocked(api.fetchCloudContactStatus).mockRejectedValueOnce(new Error("initial failure"));
      render(<CloudContactSettings />);
      await screen.findByText("Contact settings could not be loaded.");
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(1);
    }

    it("shows a pending retry and ignores repeated activation", async () => {
      await renderFailedLoad();
      const pending = deferred<api.CloudContactStatus>();
      vi.mocked(api.fetchCloudContactStatus).mockReturnValueOnce(pending.promise);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
      const retrying = await screen.findByRole("button", { name: "Retrying…" });
      expect(retrying).toBeDisabled();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();

      fireEvent.click(retrying);
      fireEvent.click(retrying);
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2);

      pending.resolve(emptyStatus);
      expect(await screen.findByLabelText("Email address")).toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /Retry/ })).not.toBeInTheDocument();
      expect(screen.queryByText("Contact settings could not be loaded.")).not.toBeInTheDocument();
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2);
    });

    it("shows the retry error and re-enables Retry after another failure", async () => {
      await renderFailedLoad();
      const pending = deferred<api.CloudContactStatus>();
      vi.mocked(api.fetchCloudContactStatus).mockReturnValueOnce(pending.promise);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
      await screen.findByRole("button", { name: "Retrying…" });
      pending.reject(new Error("still unavailable"));

      expect(await screen.findByRole("alert")).toHaveTextContent("still unavailable");
      const retry = screen.getByRole("button", { name: "Retry" });
      expect(retry).toBeEnabled();
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2);

      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce(emptyStatus);
      fireEvent.click(retry);

      expect(await screen.findByLabelText("Email address")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(3);
    });

    it("does not start verification, confirmation or removal while retrying", async () => {
      await renderFailedLoad();
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce(emptyStatus);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
      await screen.findByLabelText("Email address");

      expect(api.startCloudContactVerification).not.toHaveBeenCalled();
      expect(api.confirmCloudContactVerification).not.toHaveBeenCalled();
      expect(api.revokeCloudContact).not.toHaveBeenCalled();
    });
  });

  describe("disabled enrolment", () => {
    const disabledStatus: api.CloudContactStatus = { ...emptyStatus, enrolmentAvailable: false };

    function expectEnrolmentUnavailable() {
      expect(screen.getByText("Email contact setup is not enabled on this instance.")).toBeInTheDocument();
      expect(screen.queryByLabelText("Email address")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: /^(Send|Resend) verification link$/ })).not.toBeInTheDocument();
      expect(screen.queryByText("Email contact settings require a newer Sotto server version.")).not.toBeInTheDocument();
      expect(screen.queryByRole("alert")).not.toBeInTheDocument();
      expect(api.startCloudContactVerification).not.toHaveBeenCalled();
      expect(api.confirmCloudContactVerification).not.toHaveBeenCalled();
    }

    it("shows an empty contact without offering setup or removal", async () => {
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(disabledStatus);

      render(<CloudContactSettings />);

      expect(await screen.findByText("No verified email contact is set.")).toBeInTheDocument();
      expectEnrolmentUnavailable();
      expect(screen.queryByRole("button", { name: "Remove verified email" })).not.toBeInTheDocument();
      expect(api.fetchCloudContactStatus).toHaveBeenCalledOnce();
      expect(api.revokeCloudContact).not.toHaveBeenCalled();
    });

    it.each([
      { pending: "without a pending request", pendingExpiresAtEpoch: null },
      { pending: "with a pending request", pendingExpiresAtEpoch: 1_900_000_000 },
    ])("keeps an existing contact removable $pending and setup disabled after removal", async ({ pendingExpiresAtEpoch }) => {
      vi.mocked(api.fetchCloudContactStatus)
        .mockResolvedValueOnce({
          ...disabledStatus,
          email: {
            contactId: "contact-1",
            maskedDestination: "p***@example.test",
            verifiedAtEpoch: 1_800_000_000,
          },
          pendingExpiresAtEpoch,
        })
        .mockResolvedValue(disabledStatus);
      vi.mocked(api.revokeCloudContact).mockResolvedValue(undefined);

      render(<CloudContactSettings />);

      expect(await screen.findByText("p***@example.test")).toBeInTheDocument();
      expectEnrolmentUnavailable();
      const remove = screen.getByRole("button", { name: "Remove verified email" });
      expect(remove).toBeEnabled();
      expect(api.revokeCloudContact).not.toHaveBeenCalled();
      fireEvent.click(remove);

      expect(await screen.findByText("No verified email contact is set.")).toBeInTheDocument();
      expect(screen.getByRole("status")).toHaveTextContent("Lifecycle email contact removed.");
      expect(screen.queryByText("p***@example.test")).not.toBeInTheDocument();
      expect(screen.queryByRole("button", { name: "Remove verified email" })).not.toBeInTheDocument();
      expectEnrolmentUnavailable();
      expect(api.revokeCloudContact).toHaveBeenCalledOnce();
      expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2);
    });
  });

  it("explains that older servers do not support contact settings", async () => {
    vi.mocked(api.fetchCloudContactStatus).mockRejectedValue(new api.UnsupportedCloudContactError());
    render(<CloudContactSettings />);

    expect(await screen.findByText("Email contact settings require a newer Sotto server version.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Send verification link" })).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows only a safe delivery summary without exposing provider identifiers", async () => {
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue({
      email: null,
      latestDelivery: { state: "suppressed", updatedAtEpoch: 1_800_000_000 },
      pendingExpiresAtEpoch: null,
      enrolmentAvailable: true,
    });
    render(<CloudContactSettings />);

    expect(await screen.findByText(
      "Email delivery is paused because the address could not accept a previous message.",
    )).toBeInTheDocument();
    expect(screen.queryByText(/provider-message|@example\.test/)).not.toBeInTheDocument();
  });

  const deliveryCases: Array<[api.CloudEmailDeliveryState, string]> = [
    ["queued", "The latest lifecycle email is queued."],
    ["accepted", "The email service accepted the latest lifecycle email; delivery is not yet confirmed."],
    ["delivery_unknown", "We could not confirm whether the latest lifecycle email was sent. Check your inbox before requesting help."],
    ["delivered", "The email service confirmed delivery of the latest lifecycle email."],
    ["failed", "The latest lifecycle email could not be sent."],
    ["bounced", "The latest lifecycle email was returned by the recipient mail server. Verify a different address to resume email notices."],
  ];

  it.each(deliveryCases)("shows the %s delivery summary", async (state, message) => {
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(deliveryStatus(state));
    render(<CloudContactSettings />);

    await waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(message));
  });

  it.each([
    ["null", emptyStatus],
    ["omitted", { email: null, pendingExpiresAtEpoch: null, enrolmentAvailable: true }],
  ])("keeps contact controls without a delivery summary when it is %s", async (_case, status) => {
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue(status);
    render(<CloudContactSettings />);

    expect(await screen.findByLabelText("Email address")).toBeInTheDocument();
    await enterAddress("person@example.test");
    expect(screen.getByRole("button", { name: "Send verification link" })).toBeEnabled();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("replaces the delivery summary after a contact status refresh", async () => {
    vi.mocked(api.fetchCloudContactStatus)
      .mockResolvedValueOnce(deliveryStatus("queued"))
      .mockResolvedValueOnce(deliveryStatus("delivered"));
    vi.mocked(api.startCloudContactVerification).mockResolvedValue(undefined);
    render(<CloudContactSettings />);

    expect(await screen.findByText("The latest lifecycle email is queued.")).toBeInTheDocument();
    await enterAddress("person@example.test");
    sendLink();

    expect(await screen.findByText("The email service confirmed delivery of the latest lifecycle email.")).toBeInTheDocument();
    expect(screen.queryByText("The latest lifecycle email is queued.")).not.toBeInTheDocument();
    expect(api.fetchCloudContactStatus).toHaveBeenCalledTimes(2);
  });

  async function emailForm(address: string) {
    const input = await screen.findByLabelText("Email address");
    fireEvent.change(input, { target: { value: address } });
    const form = input.closest("form");
    expect(form).not.toBeNull();
    return form as HTMLFormElement;
  }

  it("sends the verification link when the email form is submitted, as Enter does", async () => {
    render(<CloudContactSettings />);
    fireEvent.submit(await emailForm("person@example.test"));

    expect(await screen.findByRole("status")).toHaveTextContent(
      "If this address can be used, a verification message will arrive shortly.",
    );
    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();
    expect(api.startCloudContactVerification).toHaveBeenCalledWith("person@example.test", expect.any(String));
  });

  it("sends one request while a verification request is in flight", async () => {
    let finish!: () => void;
    vi.mocked(api.startCloudContactVerification).mockReturnValue(new Promise<void>((resolve) => {
      finish = resolve;
    }));
    render(<CloudContactSettings />);
    const form = await emailForm("person@example.test");

    fireEvent.submit(form);
    await waitFor(() => expect(screen.getByLabelText("Email address")).toBeDisabled());
    fireEvent.submit(form);
    fireEvent.click(screen.getByRole("button", { name: "Send verification link" }));

    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();
    finish();
    expect(await screen.findByRole("status")).toHaveTextContent("a verification message will arrive shortly");
  });

  it("does not submit an empty address", async () => {
    render(<CloudContactSettings />);
    fireEvent.submit(await emailForm("   "));

    expect(screen.getByRole("button", { name: "Send verification link" })).toBeDisabled();
    expect(api.startCloudContactVerification).not.toHaveBeenCalled();
  });

  it("resends through the same form while a verification request is pending, and leaves removal alone", async () => {
    const request = deferred();
    vi.mocked(api.startCloudContactVerification).mockReturnValue(request.promise);
    vi.mocked(api.fetchCloudContactStatus).mockResolvedValue({
      email: {
        contactId: "contact-verified",
        maskedDestination: "p***@example.test",
        verifiedAtEpoch: 1_800_000_000,
      },
      latestDelivery: null,
      pendingExpiresAtEpoch: 1_900_000_000,
      enrolmentAvailable: true,
    });
    render(<CloudContactSettings />);
    const form = await emailForm("next@example.test");

    expect(screen.getByRole("button", { name: "Resend verification link" })).toHaveAttribute("type", "submit");
    expect(screen.getByRole("button", { name: "Remove verified email" })).not.toHaveAttribute("type", "submit");
    fireEvent.submit(form);

    expect(screen.getByText(requesting)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Resend verification link" })).toBeDisabled();
    expect(api.startCloudContactVerification).toHaveBeenCalledWith(
      "next@example.test",
      expect.any(String),
    );
    expect(api.revokeCloudContact).not.toHaveBeenCalled();

    request.reject(new Error("verification service unavailable"));
    expect(await screen.findByRole("alert")).toHaveTextContent("verification service unavailable");
    expect(screen.queryByText(requesting)).not.toBeInTheDocument();
    expect(screen.getByLabelText("Email address")).toHaveValue("next@example.test");
    expect(screen.getByRole("button", { name: "Resend verification link" })).toBeEnabled();
    expect(api.startCloudContactVerification).toHaveBeenCalledOnce();
  });

  describe("pending verification expiry display", () => {
    it("stops describing a pending request once its deadline passes on an open page", async () => {
      vi.useFakeTimers({ toFake: ["Date", "setTimeout", "clearTimeout"] });
      try {
        const start = new Date("2027-01-15T12:00:00.000Z");
        vi.setSystemTime(start);
        vi.mocked(api.fetchCloudContactStatus).mockResolvedValue({
          ...emptyStatus,
          pendingExpiresAtEpoch: start.getTime() / 1000 + 1,
        });

        render(<CloudContactSettings />);
        await act(async () => {
          await vi.advanceTimersByTimeAsync(0);
        });
        expect(screen.getByText(/A verification request is pending and expires/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Resend verification link" })).toBeInTheDocument();

        act(() => {
          vi.advanceTimersByTime(2000);
        });
        expect(screen.queryByText(/A verification request is pending/)).not.toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send verification link" })).toBeDisabled();
        fireEvent.change(screen.getByLabelText("Email address"), { target: { value: "next@example.test" } });
        expect(screen.getByRole("button", { name: "Send verification link" })).toBeEnabled();
        expect(api.startCloudContactVerification).not.toHaveBeenCalled();
      } finally {
        vi.useRealTimers();
      }
    });

    it("renders the expiry date, time and time zone in a semantic <time> element for two distinct times on the same date", async () => {
      // 2027-01-15T12:00:00.000Z and 2027-01-15T13:00:00.000Z fall on the same local date in every time zone.
      const firstEpoch = 1_800_014_400;
      const secondEpoch = 1_800_018_000;

      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce({
        ...emptyStatus,
        pendingExpiresAtEpoch: firstEpoch,
      });

      const { unmount } = render(<CloudContactSettings />);

      const firstParagraph = await screen.findByText(/A verification request is pending/);
      const firstTime = firstParagraph.querySelector("time");
      expect(firstTime).not.toBeNull();
      expect(firstTime).toHaveAttribute("datetime", "2027-01-15T12:00:00.000Z");
      expect(firstTime?.textContent).toMatch(/2027/);
      expect(firstTime?.textContent).toMatch(/\d{1,2}:\d{2}/);
      expect(firstParagraph).toHaveTextContent("You can request another link if it expires.");
      expect(screen.getByRole("button", { name: "Resend verification link" })).toBeInTheDocument();

      const firstVisibleText = firstTime?.textContent;
      unmount();

      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce({
        ...emptyStatus,
        pendingExpiresAtEpoch: secondEpoch,
      });

      render(<CloudContactSettings />);

      const secondParagraph = await screen.findByText(/A verification request is pending/);
      const secondTime = secondParagraph.querySelector("time");
      expect(secondTime).not.toBeNull();
      expect(secondTime).toHaveAttribute("datetime", "2027-01-15T13:00:00.000Z");
      expect(secondTime?.textContent).toMatch(/2027/);
      expect(secondTime?.textContent).toMatch(/\d{1,2}:\d{2}/);
      expect(secondTime?.textContent).not.toBe(firstVisibleText);
      expect(screen.getByRole("button", { name: "Resend verification link"} )).toBeInTheDocument();
      expect(api.startCloudContactVerification).not.toHaveBeenCalled();
    });

    it("shows no pending-expiry message when pendingExpiresAtEpoch is null", async () => {
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce({
        ...emptyStatus,
        pendingExpiresAtEpoch: null,
      });

      render(<CloudContactSettings />);

      expect(await screen.findByLabelText("Email address")).toBeInTheDocument();
      expect(screen.queryByText(/verification request is pending/i)).not.toBeInTheDocument();
      expect(document.querySelector("time")).toBeNull();
      expect(screen.getByRole("button", { name: "Send verification link" })).toBeInTheDocument();
    });

    it.each([
      ["NaN", Number.NaN],
      ["Infinity", Number.POSITIVE_INFINITY],
      ["out-of-range epoch", 1e20],
    ])("retains generic pending guidance without rendering Invalid Date when pendingExpiresAtEpoch is %s", async (__label, invalidEpoch) => {
      vi.mocked(api.fetchCloudContactStatus).mockResolvedValueOnce({
        ...emptyStatus,
        pendingExpiresAtEpoch: invalidEpoch,
      });

      render(<CloudContactSettings />);

      expect(await screen.findByText("A verification request is pending. You can request another link if it expires."),).toBeInTheDocument();
      expect(screen.queryByText(/Invalid Date/i)).not.toBeInTheDocument();
      expect(document.querySelector("time")).toBeNull();
      expect(screen.getByRole("button", { name: "Resend verification link" })).toBeInTheDocument();
    });
  });
});
