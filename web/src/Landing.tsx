import { useEffect, useRef, useState } from "react";

import { fetchCommunity, type Community } from "./api";
import { landingFaqs, landingSpecs } from "./seo/pages";
import { guideDirectoryHtml, inlineHtml } from "./seo/snapshot";
import "./styles/landing.css";

const REPO = "https://github.com/getsotto/sotto";
const INSTALL_CMD =
  "curl -fsSL https://raw.githubusercontent.com/getsotto/sotto/main/install.sh | sh";
const POWERSHELL_INSTALL_CMD =
  "irm https://raw.githubusercontent.com/getsotto/sotto/main/install.ps1 | iex";
const CLOUD_PRICING_VISIBLE = import.meta.env.VITE_CLOUD_PRICING_VISIBLE === "true";

// The marketing page an anonymous visitor gets at `/`. The vault app lives at /app; this page's
// job is the top of the funnel: see it → install it. Everything is real, selectable text - the
// terminal below is a transcript of actual CLI output, not an image.
export function Landing({
  cloudPricingVisible = CLOUD_PRICING_VISIBLE,
}: { cloudPricingVisible?: boolean } = {}) {
  return (
    <main className="landing">
      <header>
        <span className="wordmark">Sotto</span>
        <nav aria-label="Site">
          <a href="#how">How it works</a>
          <a href="#trust">Trust</a>
          <a href="#pricing">Pricing</a>
          <a href="#guides">Guides</a>
          <a href={REPO}>GitHub</a>
          <a className="login" href="/app">
            Log in
          </a>
        </nav>
      </header>

      <section className="hero" id="install">
        <h1>
          Stop Slacking your <code>.env</code> files.
        </h1>
        <p className="lead">
          Sotto is an <a href="/open-source-secret-manager">open-source secret manager</a> for
          developers. Import a <code>.env</code> file, run your app with a local vault or share
          an encrypted environment with your team. Secret names and values are encrypted on
          your device before they sync.
        </p>
        <div className="install">
          <code>{INSTALL_CMD}</code>
          <CopyButton
            text={INSTALL_CMD}
            label="Copy macOS/Linux install command"
          />
        </div>
        <p className="muted">On Windows, run this in PowerShell:</p>
        <div className="install">
          <code>{POWERSHELL_INSTALL_CMD}</code>
          <CopyButton
            text={POWERSHELL_INSTALL_CMD}
            label="Copy Windows PowerShell install command"
          />
        </div>
        <p className="muted">
          Prebuilt, signed binaries are available for macOS, Linux, and Windows x86_64. The
          installers verify the archive&rsquo;s SHA-256 checksum and, when <code>cosign</code> is
          installed, its Sigstore signature. Read the{" "}
          <a href={`${REPO}/blob/main/install.sh`}>shell installer</a> or the{" "}
          <a href={`${REPO}/blob/main/install.ps1`}>PowerShell installer</a>. For manual installation,
          download the ZIP for Windows or the .tar.gz for macOS and Linux from{" "}
          <a href={`${REPO}/releases`}>releases</a>.
        </p>
      </section>

      <Terminal />

      <section id="how">
        <h2>How it works</h2>
        <ol className="steps">
          <li>
            <strong>Encrypt locally.</strong> Your master password and Secret Key protect your local
            identity. Each environment has its own vault key.
          </li>
          <li>
            <strong>Sync ciphertext.</strong> The server stores encrypted snapshots and the
            metadata it needs to manage access, including account identities and environment
            revisions. Secret names and values stay encrypted.
          </li>
          <li>
            <strong>Decrypt on your devices.</strong> One Rust crypto core runs everywhere: the{" "}
            <a href="/cli-secret-manager">CLI secret manager</a> natively, the browser through
            WebAssembly, with golden vectors in CI proving both produce identical bytes.
          </li>
        </ol>
        <p>
          To <a href="/share-env-files">share a <code>.env</code> with your team</a>, grant each
          member access to the environment they need. Each device decrypts its own copy of the
          environment key. Use Sotto as an encrypted{" "}
          <a href="/dotenv-alternative">dotenv alternative</a> locally, inject{" "}
          <a href="/ci-cd-secret-manager">CI/CD secrets</a> with expiring machine tokens, or send{" "}
          <a href="/one-time-secret-links">one-time secret links</a> with a view limit and expiry.
        </p>
      </section>

      <section id="facts">
        <h2>At a glance</h2>
        <dl className="facts">
          {landingSpecs.map((spec) => (
            <div key={spec.label}>
              <dt>{spec.label}</dt>
              <dd dangerouslySetInnerHTML={{ __html: inlineHtml(spec.value) }} />
            </div>
          ))}
        </dl>
      </section>

      <section id="trust">
        <h2>Should you trust this?</h2>
        <p>
          Not blindly. Sotto is pre-1.0 and has <strong>not had a third-party cryptographic
            audit</strong> yet. You should know that before putting anything important in it. Here
          is what you can verify yourself, today:
        </p>
        <ul>
          <li>
            A published <a href={`${REPO}/blob/main/THREAT-MODEL.md`}>threat model</a> with
            explicit non-goals.
          </li>
          <li>
            One shared crypto core: the CLI and the browser client run the same Rust code, held
            to byte-for-byte golden vectors in CI.
          </li>
          <li>
            Sigstore-signed releases with a documented{" "}
            <a href={`${REPO}/blob/main/SECURITY.md`}>verification procedure</a>.
          </li>
          <li>
            Telemetry is four anonymous fields, opt-out, and pinned by a unit test so it cannot
            quietly grow.
          </li>
          <li>Apache-2.0, and self-hostable from one docker-compose.</li>
        </ul>
        <p>
          Honest guidance: use it for your team&rsquo;s development and staging secrets today.
          Keep the production crown jewels where they are until the audit.
        </p>
      </section>

      <section id="pricing">
        <h2>Pricing</h2>
        {cloudPricingVisible ? <CloudPricing /> : <CloudPricingNotPublished />}
      </section>

      <CommunitySection />

      <section id="start">
        <h2>Get started</h2>
        <pre className="quickstart">
          <code>{`sotto init                   # create your identity; SAVE the Emergency Kit
sotto set DATABASE_URL       # hidden prompt; encrypted before it touches disk
sotto import .env            # optional: pull in an existing file, still encrypted locally
sotto run -- npm start       # inject secrets into any command
sotto login && sotto push    # optional: sync ciphertext via getsotto.co.uk
sotto share DATABASE_URL     # choose link limits for one secret`}</code>
        </pre>
        <p>
          You can work offline with a local vault. Run <code>sotto login</code> when you want to
          sync. To send one value, <a href="/share-secrets-securely">choose who needs access</a>
          {" "}and check when it should end.
        </p>
      </section>

      <section id="faq">
        <h2>Frequently asked questions</h2>
        {landingFaqs.map((faq, index) => (
          <details key={faq.q} open={index === 0}>
            <summary>{faq.q}</summary>
            <p dangerouslySetInnerHTML={{ __html: inlineHtml(faq.a) }} />
          </details>
        ))}
      </section>

      <section id="guides">
        <h2>Developer guides</h2>
        <p>Looking for a specific command or error? <a href="/help">Search the Sotto help centre</a>.</p>
        <nav aria-label="Guides" dangerouslySetInnerHTML={{ __html: guideDirectoryHtml() }} />
      </section>

      <footer>
        <nav aria-label="Footer">
          <a href={REPO}>GitHub</a>
          <a href="#open-source">Contribute</a>
          <a href={`${REPO}/releases`}>Releases</a>
          <a href={`${REPO}/blob/main/THREAT-MODEL.md`}>Threat model</a>
          <a href={`${REPO}/blob/main/SECURITY.md`}>Security policy</a>
          <a href={`${REPO}/blob/main/deploy/README.md`}>Run your own</a>
          {STATUS_URL && <a href={STATUS_URL}>Status</a>}
          <a href="/app">Log in</a>
        </nav>
        <p className="muted">
          Sotto takes its name from <em>sotto voce</em>: in a low voice, in confidence. Apache-2.0.
        </p>
      </footer>
    </main>
  );
}

function CloudPricingNotPublished() {
  return (
    <>
      <div className="plans">
        <div className="plan">
          <h3>Local and self-hosted</h3>
          <p className="price">Free</p>
          <ul>
            <li>Open-source Sotto, running on your devices or your own server</li>
            <li>Keep control of hosting and operating costs</li>
            <li>Share links remain free for recipients</li>
          </ul>
        </div>
      </div>
      <p className="muted">
        Cloud availability and current billing options are shown after sign-in.{" "}
        <a href="/cloud">Check your Cloud account</a>. New personal hosted access starts after
        payment is confirmed. Or run it yourself: the <a href={`${REPO}/blob/main/deploy/README.md`}>server is
          self-hostable</a> and Apache-2.0.
      </p>
    </>
  );
}

function CloudPricing() {
  return (
    <>
      <div className="plans">
        <div className="plan">
          <h3>Local and self-hosted</h3>
          <p className="price">Free</p>
          <ul>
            <li>Open-source Sotto, running on your devices or your own server</li>
            <li>Keep control of hosting and operating costs</li>
            <li>Share links remain free for recipients</li>
          </ul>
        </div>
        <div className="plan">
          <h3>Sotto Cloud</h3>
          <p className="price">£2.99<span className="per"> / person / month</span></p>
          <ul>
            <li>Or £29.99 per person / year</li>
            <li>First 100 named paid seats: £1.99 monthly for 12 months, then £2.99; or £19.99 for the first year, then £29.99</li>
            <li>No trial; hosted access starts after payment is confirmed</li>
          </ul>
        </div>
      </div>
      <p className="muted">
        Cloud is operated by Sotto and has no SLA. The source is open and can be self-hosted.
        Prices and applicable taxes are confirmed at checkout. Free one-time links have a limit
        of three active links per account, one view each, with a seven-day expiry.
      </p>
      <SelfHostedPricingNote />
    </>
  );
}

function SelfHostedPricingNote() {
  return (
    <p className="muted">
      Or run it yourself: the <a href={`${REPO}/blob/main/deploy/README.md`}>server is
        self-hostable</a> and Apache-2.0.
    </p>
  );
}

// Only rendered when a deployment has a status page of its own. There is no sensible default:
// falling back to the hosted deployment's page would point a self-hoster's users at somebody
// else's uptime, which is worse than no link at all.
const STATUS_URL = import.meta.env.VITE_STATUS_URL?.trim();

const GOOD_FIRST =
  `${REPO}/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22`;

function CommunitySection() {
  const [stats, setStats] = useState<Community | null>(null);

  useEffect(() => {
    void fetchCommunity().then(setStats);
  }, []);

  const summary = communitySummary(stats);

  return (
    <section id="open-source">
      <h2>Open source</h2>
      <p>
        Apache-2.0. One repo, one crypto core. Star it if Sotto saved you from pasting a{" "}
        <code>.env</code> into Slack; pick a good first issue if you want to help.
      </p>
      {summary !== null ? <p className="muted community-stats">{summary}</p> : null}
      {stats !== null && stats.contributors.length > 1 ? (
        <p className="muted">
          {stats.contributors.map((c, i) => (
            <span key={c.login}>
              {i > 0 ? ", " : null}
              <a href={c.htmlUrl}>{c.login}</a>
            </span>
          ))}
        </p>
      ) : null}
      <p className="community-actions">
        <a href={REPO}>Star on GitHub</a>
        <a href={GOOD_FIRST}>Good first issues</a>
        <a href={`${REPO}/blob/main/CONTRIBUTING.md`}>Contributing</a>
        {stats !== null && stats.contributorCount > stats.contributors.length && (
          <a href={`${REPO}/graphs/contributors`}>View all contributors on GitHub</a>
        )}
      </p>
    </section>
  );
}

function communitySummary(stats: Community | null): string | null {
  if (stats === null) {
    return null;
  }
  const parts: string[] = [];
  if (stats.stars > 0) {
    parts.push(`${stats.stars} ${stats.stars === 1 ? "star" : "stars"}`);
  }
  if (stats.forks > 0) {
    parts.push(`${stats.forks} ${stats.forks === 1 ? "fork" : "forks"}`);
  }
  if (stats.contributorCount > 1) {
    parts.push(`${stats.contributorCount} contributors`);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

function CopyButton({ text, label }: { text: string; label: string }) {
  const [status, setStatus] = useState<"idle" | "copying" | "copied" | "failed">("idle");
  const copyingRef = useRef(false);
  const accessibleName = status === "copied" ? label.replace(/^Copy /, "Copied ") : label;

  useEffect(() => {
    if (status !== "copied") {
      return;
    }
    const timer = setTimeout(() => setStatus("idle"), 2000);
    return () => clearTimeout(timer);
  }, [status]);

  async function copy() {
    // Do not let a slower, earlier write replace the feedback for a later write.
    if (copyingRef.current) {
      return;
    }
    copyingRef.current = true;
    setStatus("copying");
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("clipboard unavailable");
      }
      await navigator.clipboard.writeText(text);
      setStatus("copied");
    } catch {
      setStatus("failed");
    } finally {
      copyingRef.current = false;
    }
  }

  return (
    <>
      <button
        className="sm"
        type="button"
        aria-label={accessibleName}
        aria-live="polite"
        disabled={status === "copying"}
        onClick={() => void copy()}
      >
        {status === "copied" ? "Copied" : status === "copying" ? "Copying…" : "Copy"}
      </button>
      {status === "failed" && (
        <p className="copy-error" role="alert">Copy failed. Select the command above and copy it manually.</p>
      )}
    </>
  );
}

// A transcript of a real session - the strings match what the CLI actually prints. CSS reveals it
// line by line on load (see landing.css); with reduced motion, or once finished, it is simply a
// static, selectable code block. The share link is the page's one loud value.
function Terminal() {
  return (
    <pre className="term">
      <code>
        <span className="line l1">
          <span className="prompt">$ </span>
          <span className="cmd c1">sotto init</span>
        </span>
        {"\n"}
        <span className="line l2 dim">{"  Save your Emergency Kit - these cannot be recovered:"}</span>
        {"\n"}
        <span className="line l3 dim">
          {"    Secret Key:   "}
          <span className="accent">SK1-9FKQ-XXXX-XXXX-XXXX</span>
        </span>
        {"\n"}
        <span className="line l4 dim">{"initialised `acme-api` (dev)"}</span>
        {"\n\n"}
        <span className="line l5">
          <span className="prompt">$ </span>
          <span className="cmd c2">sotto set DATABASE_URL</span>
        </span>
        {"\n"}
        <span className="line l6 dim">Value:</span>
        {"\n"}
        <span className="line l7 dim">set DATABASE_URL (acme-api/dev)</span>
        {"\n\n"}
        <span className="line l8">
          <span className="prompt">$ </span>
          <span className="cmd c3">sotto run -- npm start</span>
        </span>
        {"\n"}
        <span className="line l9">ready on http://localhost:3000</span>
        {"\n\n"}
        <span className="line l10">
          <span className="prompt">$ </span>
          <span className="cmd c4">sotto login</span>
        </span>
        {"\n\n"}
        <span className="line l11">
          <span className="prompt">$ </span>
          <span className="cmd c5">sotto push</span>
        </span>
        {"\n"}
        <span className="line l12 dim">pushed acme-api/dev - revision 1</span>
        {"\n\n"}
        <span className="line l13">
          <span className="prompt">$ </span>
          <span className="cmd c6">sotto share DATABASE_URL</span>
        </span>
        {"\n"}
        <span className="line l14 dim">{"share link (acme-api/dev) - burns after 1 view(s):"}</span>
        {"\n"}
        <span className="line l15 value">{"https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"}</span>
        {"\n\n"}
        <span className="line l16">
          <span className="prompt">$ </span>
          <span className="cursor" />
        </span>
      </code>
    </pre>
  );
}
