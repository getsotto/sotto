import { useEffect } from "react";
import type { SeoPageData } from "./pages";
import { snapshotFor } from "./snapshot";
import "./seo.css";

// Opens the question named by the URL fragment (e.g. #faq-what-do-i-need) so a
// shared question link shows its answer. Closed <details> do not reveal their
// content on fragment load in every browser, so this is done explicitly.
function openFragmentQuestion() {
  let id: string;
  try {
    id = decodeURIComponent(window.location.hash.slice(1));
  } catch {
    // A malformed escape such as #%E0%A4%A is not a question id; leave the page as it is.
    return;
  }
  if (!id) return;
  const target = document.getElementById(id);
  if (target instanceof HTMLDetailsElement) {
    target.open = true;
    target.scrollIntoView();
  }
}

// Renders the pre-built guide string rather than JSX. The string is authored
// constants (see pages.ts), never user input - and sharing this serializer
// with the build is what keeps the prerendered page identical to this output.
export function SeoPage({ page }: { page: SeoPageData }) {
  useEffect(() => {
    openFragmentQuestion();
    window.addEventListener("hashchange", openFragmentQuestion);
    return () => window.removeEventListener("hashchange", openFragmentQuestion);
  }, [page]);
  return <div dangerouslySetInnerHTML={{ __html: snapshotFor(page) }} />;
}
