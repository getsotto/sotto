import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { SeoPage } from "./SeoPage";
import { guideBySlug } from "./pages";

const page = guideBySlug("self-hosted-secret-management")!;

function detailsById(id: string): HTMLDetailsElement {
  const element = document.getElementById(id);
  if (!(element instanceof HTMLDetailsElement)) throw new Error(`missing details #${id}`);
  return element;
}

function setHash(hash: string) {
  window.history.replaceState(null, "", `/self-hosted-secret-management${hash}`);
}

afterEach(() => {
  cleanup();
  setHash("");
});

describe("question permalinks in the browser", () => {
  it("opens and scrolls to the question named by the fragment on mount", () => {
    setHash("#faq-what-do-i-need");
    const scrollSpy = { called: false };
    const original = HTMLElement.prototype.scrollIntoView;
    HTMLElement.prototype.scrollIntoView = () => {
      scrollSpy.called = true;
    };
    try {
      const view = render(<SeoPage page={page} />);
      expect(detailsById("faq-what-do-i-need").open).toBe(true);
      expect(scrollSpy.called).toBe(true);
      view.unmount();
    } finally {
      HTMLElement.prototype.scrollIntoView = original;
    }
  });

  it("opens a question when the fragment changes after mount", () => {
    setHash("");
    render(<SeoPage page={page} />);
    const target = detailsById("faq-who-can-read-my-secrets");
    expect(target.open).toBe(false);
    setHash("#faq-who-can-read-my-secrets");
    window.dispatchEvent(new HashChangeEvent("hashchange"));
    expect(target.open).toBe(true);
  });

  it("keeps the default expanded first question when there is no fragment", () => {
    setHash("");
    render(<SeoPage page={page} />);
    const questions = Array.from(document.querySelectorAll("details"));
    expect(questions[0].open).toBe(true);
    expect(questions.slice(1).every((item) => !item.open)).toBe(true);
  });

  it("keeps the summary toggles working after a fragment opens a question", () => {
    setHash("#faq-what-do-i-need");
    render(<SeoPage page={page} />);
    const target = detailsById("faq-what-do-i-need");
    const summary = target.querySelector("summary")!;
    fireEvent.click(summary);
    expect(target.open).toBe(false);
    fireEvent.click(summary);
    expect(target.open).toBe(true);
  });

  it("ignores a malformed fragment without throwing", () => {
    setHash("#%E0%A4%A");
    expect(() => render(<SeoPage page={page} />)).not.toThrow();
    expect(() => window.dispatchEvent(new HashChangeEvent("hashchange"))).not.toThrow();
    expect(document.querySelectorAll("details")[0].open).toBe(true);
  });
});
