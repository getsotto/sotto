// Guide page content: one entry per indexable guide route (`/<slug>`), plus
// the landing page's facts and FAQ list so visible copy, JSON-LD, Markdown
// twins, and llms-full.txt stay identical by construction.
//
// Each entry is the single source of truth for its page. React renders it
// (`SeoPage`) and the build inlines the identical string for crawlers
// (`snapshot.ts`), so the two cannot drift apart by construction.
//
// House rules, same as the landing page: British English, no em or en dashes.
// Inline `backticks` become <code> and `[label](url)` becomes <a> in prose
// fields; terminal lines are literal CLI transcripts and must match what the
// binary actually prints (see the format strings in crates/cli/src/main.rs).
//
export interface SeoStep {
  head: string;
  body: string;
}

export interface SeoFaq {
  q: string;
  a: string;
}

export interface SeoFact {
  label: string;
  value: string;
}

export interface SeoComparison {
  title: string;
  intro?: string;
  columns: string[];
  rows: string[][];
}

export type SeoTerminalKind = "cmd" | "dim" | "value";

export interface SeoTerminalLine {
  text: string;
  kind: SeoTerminalKind;
}

export interface SeoPageData {
  slug: string;
  topic: "Sharing" | "Local development" | "Automation" | "Deployment";
  // Update only when this guide changes materially. Omit unknown dates.
  updated?: string;
  navLabel: string;
  tabTitle: string;
  description: string;
  keywords: string[];
  h1: string;
  lead: string;
  quickFacts?: SeoFact[];
  ctaSecondary: { label: string; href: string };
  stepsTitle: string;
  steps: [SeoStep, SeoStep, SeoStep];
  comparison?: SeoComparison;
  example?: { title: string; language: "sh" | "yaml" | "dotenv"; code: string; note: string };
  terminal: SeoTerminalLine[];
  faqs: SeoFaq[];
  citations?: string[];
  closingTitle: string;
  closingBody: string;
}

export const landingUpdated = "2026-12-30";

export const landingSpecs: SeoFact[] = [
  {
    label: "Category",
    value: "Open-source, zero-knowledge secret manager and CLI (`getsotto`)",
  },
  {
    label: "Cryptography",
    value: "Argon2id + secret key, XChaCha20-Poly1305 AEAD with AAD, X25519 sealed-box grants",
  },
  {
    label: "Implementation",
    value: "Single Rust core (`sotto-core`) compiled to native CLI and browser WebAssembly",
  },
  {
    label: "Platforms",
    value: "macOS (Apple Silicon and Intel), Linux (x86_64 and ARM64), Windows x86_64, and browser",
  },
  {
    label: "Deployment",
    value: "Offline local vault, [self-hosted Docker Compose](/self-hosted-secret-management) (no plan limits), or Sotto Cloud",
  },
  {
    label: "Integrations",
    value: "[CI/CD machine tokens](/ci-cd-secret-manager), GitHub Action, [local MCP agent tasks](/ai-agent-secrets), and optional Sotto Access OIDC",
  },
  {
    label: "Licence and audit status",
    value: "Apache-2.0. Pre-1.0 with no third-party cryptographic audit yet (see [SECURITY.md](https://github.com/getsotto/sotto/blob/main/SECURITY.md))",
  },
];

export const landingFaqs: SeoFaq[] = [
  {
    q: "What is Sotto (getsotto)?",
    a: "Sotto (available at [getsotto.co.uk](https://getsotto.co.uk) and [github.com/getsotto/sotto](https://github.com/getsotto/sotto)) is an [open-source secret manager](/open-source-secret-manager) for developer teams. It encrypts `.env` values, API keys, and credentials on your device with a single Rust crypto core shared between the native CLI and the browser WebAssembly vault.",
  },
  {
    q: "How is Sotto different from keeping plaintext .env files?",
    a: "Plaintext `.env` files end up in Slack, email, screenshots, and stale laptops. Sotto works as a [dotenv alternative](/dotenv-alternative): import your file once with `sotto import .env`, inject secrets into processes in memory via `sotto run`, and sync encrypted snapshots with your team. Import leaves your source file on disk. [Try a staging import](/import-dotenv-into-sotto) to see how repeated assignments affect version history.",
  },
  {
    q: "What cryptographic algorithms does Sotto use?",
    a: "Sotto derives a master key locally from your master password (Argon2id) combined with your server-blind secret key, seals an account X25519 keypair, grants per-environment vault keys via X25519 sealed boxes, and encrypts secret names and values with XChaCha20-Poly1305 AEAD bound to associated data (AAD). Native and WebAssembly builds are pinned to identical golden vectors in CI.",
  },
  {
    q: "Can I use Sotto as a CLI secret manager in CI/CD?",
    a: "Yes. The [CLI secret manager](/cli-secret-manager) runs on macOS, Linux, and Windows, and [CI/CD secrets](/ci-cd-secret-manager) use scoped, expiring machine tokens (`SOTTO_TOKEN`) with the official GitHub Action or another CI runner. Use the [GitHub Actions smoke test](/sotto-github-actions) to check what reaches Python.",
  },
  {
    q: "Can AI coding agents run tasks with Sotto secrets?",
    a: "Yes. With [AI agent secrets (MCP)](/ai-agent-secrets), you declare fixed commands in `sotto.tasks.toml`, approve each task and environment interactively on your machine, and expose `sotto mcp` over stdio. The agent receives a task result. Review the program because it can access injected values and have side effects. [Test a refusal and revocation with MCP Inspector](/sotto-mcp-setup).",
  },
  {
    q: "Can I self-host Sotto on my own infrastructure?",
    a: "Yes. Sotto is Apache-2.0 and ships with a single Docker Compose stack for [self-hosted secret management](/self-hosted-secret-management) with no plan limits. You can also run completely locally without any server.",
  },
  {
    q: "How does Sotto compare to .env files, SOPS, or hosted secret managers?",
    a: "Sotto encrypts locally like a client-side tool while still providing versioned team sync, [environment comparisons](/compare-and-copy-environments), environment grants, CI machine tokens and view-limited links. See the full [secret manager comparison](/compare-secret-managers) for architectural trade-offs and when another tool is a better fit.",
  },
];

export const guidePages: SeoPageData[] = [
  {
    slug: "share-secrets-securely",
    topic: "Sharing",
    updated: "2026-12-29",
    navLabel: "Share secrets",
    tabTitle: "How to Share Secrets Securely with People and CI | Sotto",
    description:
      "Choose a one-time link, an environment grant or a CI token. Learn what the recipient can access, how to revoke it and when to rotate a leaked secret.",
    keywords: [
      "share secrets securely",
      "encrypted secret sharing",
      "developer secret manager",
      "sotto",
      "getsotto",
    ],
    h1: "How to share secrets securely",
    lead: "Start with who needs the secret and for how long. Send one value to a person with a short-lived link. Give teammates access to a shared environment for ongoing work. Use a scoped machine token for a build.",
    quickFacts: [
      {
        label: "One-off access",
        value: "Anyone with the complete link can use it while it is active. Add a passphrase and send it separately.",
      },
      {
        label: "Team access",
        value: "An environment grant covers every secret in that environment. Separate development from production before granting access.",
      },
      { label: "Revocation", value: "Stopping future retrievals cannot remove copies someone has already made." },
    ],
    ctaSecondary: { label: "Try a one-time link", href: "/one-time-secret-links" },
    stepsTitle: "Send one existing value",
    steps: [
      {
        head: "Check the recipient.",
        body: "Confirm their identity using a trusted contact method. For a [password](/send-password-securely), try the service’s own invitation or reset flow first.",
      },
      {
        head: "Limit the handover.",
        body: "Sign in with `sotto login` and unlock the vault. In the intended project, share a saved entry with one view and an expiry in seconds. The example uses the seven days required for free Cloud links. Revoke an unused link as soon as the handover ends.",
      },
      {
        head: "Confirm receipt.",
        body: "Send the complete URL privately and the passphrase over a second channel. Use `sotto shares ls` to check usage. A view count cannot tell you who opened it.",
      },
    ],
    terminal: [
      { text: "sotto share DEMO_KEY --views 1 --expire 604800 --passphrase", kind: "cmd" },
      { text: "sotto shares ls", kind: "cmd" },
    ],
    comparison: {
      title: "Choose how to grant access",
      columns: ["Recipient", "Method", "How to stop future access"],
      rows: [
        [
          "A contractor needs one key",
          "[One-time link](/one-time-secret-links)",
          "Revoke the link. Replace the key if it may have been copied.",
        ],
        [
          "A teammate needs updates",
          "[Grant a shared environment](/share-env-files)",
          "Remove their access and rotate credentials they could read.",
        ],
        [
          "A build needs repeat access",
          "[CI machine token](/ci-cd-secret-manager)",
          "Revoke its token ID and remove it from the runner.",
        ],
      ],
    },
    faqs: [
      {
        q: "Can Sotto read the secrets I share?",
        a: "The client encrypts the value locally. The server receives ciphertext and metadata. The part after `#` in the link contains key material and stays in the browser during the normal request. Anyone who can see the whole URL may have access.",
      },
      {
        q: "Does the recipient need a Sotto account?",
        a: "For a link, no. They can open it in a browser. A teammate receiving an environment grant needs their own account on the same server.",
      },
      {
        q: "What happens once it has been read?",
        a: "After the last allowed retrieval the server refuses new requests for that link. The recipient can still keep the value, and the encrypted record can remain on the server.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md",
    ],
    closingTitle: "If a link reaches the wrong person",
    closingBody: "Run `sotto shares revoke <token>` with the public token listed by `sotto shares ls`. If the link was used or you are unsure, [replace the exposed API key](/share-api-keys-securely) or change the password at its source.",
  },
  {
    slug: "share-env-files",
    topic: "Sharing",
    updated: "2026-12-29",
    navLabel: "Share .env files",
    tabTitle: "How to Share .env Files Securely with Your Team | Sotto",
    description:
      "Share a blank .env.example in Git and grant teammates access to encrypted values. Follow both sides of a Sotto handover and diagnose a missing grant.",
    keywords: [
      "share env files",
      "share .env securely",
      "sync .env files",
      "env secret manager",
      "sotto",
    ],
    h1: "How to share .env files with your team",
    lead: "Commit a reviewed `.env.example` with empty assignments so everyone can see which variables the app needs. Keep the live values in an encrypted environment. Each developer uses their own account to get updates.",
    quickFacts: [
      {
        label: "Just the names",
        value: "`sotto env template` prints blank assignments. Review the names before publishing them.",
      },
      {
        label: "Just one value",
        value: "A [one-time link](/one-time-secret-links) avoids granting the whole environment.",
      },
      {
        label: "Ongoing access",
        value: "A teammate needs a public key on the server, organisation membership and a grant for the environment.",
      },
    ],
    ctaSecondary: { label: "Explore the dotenv alternative", href: "/dotenv-alternative" },
    stepsTitle: "The project owner’s steps",
    steps: [
      {
        head: "Check the teammate’s account.",
        body: "Both people need their own identities on the same server. A first-time teammate should create an empty personal project with `sotto init`, save their Emergency Kit privately, then run `sotto login` and `sotto push`. The first push publishes their public key. Anyone already synced can skip this step.",
      },
      {
        head: "Check what you are uploading.",
        body: "As the owner, log in and open your organisation project or create one with `sotto init --org <org-id>`. Confirm the active environment. [Import the dotenv file](/dotenv-alternative), inspect the names with `sotto ls` and push only the environment your teammate needs. The original file remains on disk.",
      },
      {
        head: "Grant the environment.",
        body: "Invite the existing user by email, then use the returned user ID for the grant. Send the printed clone command to that teammate. Replace each placeholder with the corresponding ID.",
      },
    ],
    terminal: [
      { text: "sotto import .env", kind: "cmd" },
      { text: "sotto ls", kind: "cmd" },
      { text: "sotto push", kind: "cmd" },
      { text: "sotto org invite <org-id> dev@example.com", kind: "cmd" },
      { text: "sotto grant <user-id>", kind: "cmd" },
    ],
    example: {
      title: "The teammate’s first checkout",
      language: "sh",
      code: "sotto login\nsotto unlock\nsotto clone <project-id> <env-id> --org <org-id>\nsotto check .env.example",
      note: "Run the owner’s exact clone command in a separate directory with no `sotto.toml`. The final check assumes the project includes `.env.example`. It verifies the required names exist and accepts extra entries. Run the app with the [Sotto CLI](/cli-secret-manager).",
    },
    faqs: [
      {
        q: "Do I have to delete my .env file?",
        a: "Import leaves it in place. Keep it out of version control and backups that should not hold secrets. Once you have verified your application with `sotto run`, remove unnecessary plaintext copies. Rotate any values already committed.",
      },
      {
        q: "How do teammates get updates?",
        a: "The author runs `sotto push` after editing a value. A teammate runs `sotto pull` in the linked directory to refresh their local environment.",
      },
      {
        q: "Why does clone say I have not been granted this environment?",
        a: "An invitation alone does not give access. If the grant failed because an account key was missing, complete the first push on the same server. Ask an administrator to check the user ID with `sotto org members <org-id>` and grant the right environment. Keep `--org` in the clone command. Never exchange Emergency Kits.",
      },
      {
        q: "What if someone leaves the team?",
        a: "Review their access and remove their membership. Replace any credentials they could have copied, then push the replacements for the remaining team.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#work-with-a-team",
      "https://github.com/getsotto/sotto/blob/v0.16.0/CLI-SCRIPTING.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
    ],
    closingTitle: "Keep the template current",
    closingBody: "After adding a variable, compare `sotto env template` with the checked-in example. Review the change and [check required names in CI](/ci-cd-secret-manager) before the next deployment.",
  },
  {
    slug: "one-time-secret-links",
    topic: "Sharing",
    updated: "2026-12-29",
    navLabel: "One-time links",
    tabTitle: "One-Time Secret Links, Expiry and Revocation | Sotto",
    description:
      "Create a one-view secret link with a seven-day expiry, see when a view is used, retry a passphrase and revoke an unused link from the Sotto CLI.",
    keywords: [
      "one-time secret links",
      "burn after reading secret",
      "encrypted secret link",
      "onetimesecret alternative",
      "sotto",
    ],
    h1: "How a one-time secret link works",
    lead: "A one-view link lets the browser fetch the encrypted payload once. Opening the page leaves the view available. Choosing Reveal secret requests the payload and can use the view even if decryption fails.",
    quickFacts: [
      {
        label: "Access",
        value: "The complete link is a bearer credential. An optional passphrase adds a second requirement.",
      },
      {
        label: "Expiry",
        value: "Free Cloud links require one view and seven days (`--expire 604800`). Where custom lifetimes are available, `--expire 3600` sets one hour.",
      },
      {
        label: "Retention",
        value: "The server retains the encrypted blob after the link is used. A recipient can save what they reveal.",
      },
    ],
    ctaSecondary: { label: "How sharing works", href: "/share-secrets-securely" },
    stepsTitle: "Create and withdraw a link",
    steps: [
      {
        head: "Select the saved secret.",
        body: "Sign in and unlock the project that holds the entry. Confirm the recipient can open the link before it expires. The example uses an existing entry called `WIFI_PASSWORD`.",
      },
      {
        head: "Send both parts safely.",
        body: "Send the full URL, including the fragment after `#`, privately. Give the recipient the passphrase by another route, such as a call to a number you already know.",
      },
      {
        head: "Check the link.",
        body: "List your recent links. To withdraw a live one, use the token between `/s/` and `#` in the revoke command. Keep the rest of the link out of your shell history.",
      },
    ],
    terminal: [
      { text: "sotto share WIFI_PASSWORD --views 1 --expire 604800 --passphrase", kind: "cmd" },
      { text: "sotto shares ls", kind: "cmd" },
    ],
    example: {
      title: "Revoke an unused link",
      language: "sh",
      code: "sotto shares revoke <token>",
      note: "Replace `<token>` with the public token from the listing. If you suspect someone has already fetched the payload, change the underlying password or [rotate the key](/share-api-keys-securely).",
    },
    faqs: [
      {
        q: "Does the recipient need an account?",
        a: "No. The recipient needs a browser, the complete link and the passphrase if the sender set one.",
      },
      {
        q: "Can the secret be read twice?",
        a: "There is one successful server retrieval with `--views 1`. The open page can still show the value, and a saved copy can be read again.",
      },
      {
        q: "What if I enter the wrong passphrase?",
        a: "Keep the page open. After a successful fetch, correct the passphrase and choose Reveal secret again. The browser retries locally with the same payload. Closing or reloading the page discards it, so you may need a fresh link.",
      },
      {
        q: "How is this different from emailing the secret?",
        a: "You can withdraw a link before retrieval and set an expiry time. The message history still contains the link. Anyone who can access that history while the link is live may be able to use it.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md",
    ],
    closingTitle: "When access needs to last",
    closingBody: "If several people need the same values after each change, [grant a team environment](/share-env-files). Use a fresh invitation or a [temporary password](/send-password-securely) for a new account.",
  },
  {
    slug: "share-api-keys-securely",
    topic: "Sharing",
    updated: "2026-12-30",
    navLabel: "Share API keys",
    tabTitle: "Share API Keys Securely and Rotate Exposed Keys | Sotto",
    description:
      "Issue separate API keys for developers and builds. Learn how to grant access, test a replacement and retire a leaked key without printing it in logs.",
    keywords: [
      "share api keys securely",
      "api key manager",
      "rotate api keys",
      "developer secret manager",
      "sotto",
    ],
    h1: "How to share and rotate API keys",
    lead: "If the provider supports separate keys, issue one per person or service. Restrict each key to the operations and environment it needs. This lets you revoke a single consumer without interrupting everyone else.",
    quickFacts: [
      {
        label: "One person",
        value: "For a single handover, create a limited key and send a [one-time link](/one-time-secret-links).",
      },
      {
        label: "Shared development",
        value: "Use a [development environment grant](/share-env-files) only when its members may read every entry.",
      },
      {
        label: "Automated work",
        value: "Give a trusted build its own [CI machine token](/ci-cd-secret-manager). For an AI coding tool, consider an [approved local task](/ai-agent-secrets).",
      },
    ],
    ctaSecondary: { label: "CI/CD secrets", href: "/ci-cd-secret-manager" },
    stepsTitle: "Replace a key used by a service",
    steps: [
      {
        head: "Decide whether to revoke first.",
        body: "If someone may be using an exposed key, disable it promptly and check the provider’s activity log. For a planned change, check whether the provider supports two valid keys during the handover.",
      },
      {
        head: "Save the replacement.",
        body: "Create the new key at the provider. Check the project and environment before using the hidden `sotto set` prompt. For a synced project, confirm that your saved login points to the intended server. Use a clean shell without `SOTTO_SERVER` or `SOTTO_TOKEN` before pushing.",
      },
      {
        head: "Test the consumer.",
        body: "Refresh the service’s environment and make a low-impact authenticated request. Check the result and key ID in the provider’s logs, then revoke the previous key if it is still active.",
      },
    ],
    terminal: [
      { text: "sotto set SERVICE_API_KEY --env staging", kind: "cmd" },
      { text: "sotto push --env staging", kind: "cmd" },
    ],
    example: {
      title: "Check a local staging consumer",
      language: "sh",
      code: "(\n  if [ -n \"${SOTTO_SERVER:-}\" ]; then\n    echo 'Check the SOTTO_SERVER override before syncing.' >&2\n    exit 1\n  fi\n  unset SOTTO_TOKEN &&\n    sotto pull --env staging &&\n    sotto run --env staging -- ./check-service.sh\n)",
      note: "This example uses the server saved at login. It stops if a server override is present or if the pull fails. It clears the machine token for this check only. Use a reviewed script that checks the expected key ID without logging credentials.",
    },
    faqs: [
      {
        q: "What is the difference between a grant and a link?",
        a: "A grant lets a member retrieve updates to an environment. A link shares one value as it existed when you created it. Revoking either leaves any copies and the provider’s original key intact.",
      },
      {
        q: "How does CI get secrets?",
        a: "A machine token authorises the runner to read a specific environment. Revoking that token stops future reads through it. A copied API key remains usable at its provider until you revoke it there.",
      },
      {
        q: "Someone pasted a key in chat. Now what?",
        a: "Treat the key as exposed. Revoke it at the provider, review activity since the exposure and replace it wherever it was used. Remove the message and any copies in tickets or logs where possible.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#work-with-a-team",
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
    ],
    closingTitle: "Record the next rotation",
    closingBody: "Keep the provider’s key ID, owner, permitted scope, consumers and expiry in your inventory. Leave the key value in the vault. Test the replacement in a non-production environment first.",
  },
  {
    slug: "send-password-securely",
    topic: "Sharing",
    updated: "2026-12-29",
    navLabel: "Send passwords",
    tabTitle: "How to Send a Password Securely with a Link | Sotto",
    description:
      "Send a temporary login without putting the password in chat or email. Set a one-view limit, verify the recipient and require a change after sign-in.",
    keywords: [
      "send password securely",
      "share password safely",
      "one-time password link",
      "encrypted password sharing",
      "sotto",
    ],
    h1: "How to send a password securely",
    lead: "Use the service’s account invitation or password reset feature when available. If you must hand over a temporary login, a one-view link lets you do it without putting the password in chat or email.",
    quickFacts: [
      {
        label: "Before sending",
        value: "Check the recipient’s identity using a contact method you trust. Choose a unique temporary password.",
      },
      {
        label: "On first sign-in",
        value: "Require a password change where the service supports it. The link’s expiry does not expire the password.",
      },
      {
        label: "If misdirected",
        value: "Revoke the link, reset the password at the service and review active sessions.",
      },
    ],
    ctaSecondary: { label: "Try a one-time link", href: "/one-time-secret-links" },
    stepsTitle: "Hand over a temporary login",
    steps: [
      {
        head: "Store the temporary password.",
        body: "Set it on the target service first. In an unlocked Sotto project, save it using the hidden prompt below. Avoid putting the value into the command itself.",
      },
      {
        head: "Create a one-view link.",
        body: "Sign in to Sotto to share the entry. The example sets the seven-day expiry required on free Cloud links and asks for a passphrase. Send the full link in a private message and the passphrase by a separate route.",
      },
      {
        head: "Ask for confirmation.",
        body: "The recipient opens the link in a browser and chooses Reveal secret. Have them sign in, change the temporary password and confirm success without sending the new password back.",
      },
    ],
    terminal: [
      { text: "sotto set TEMPORARY_LOGIN", kind: "cmd" },
      { text: "sotto share TEMPORARY_LOGIN --views 1 --expire 604800 --passphrase", kind: "cmd" },
    ],
    faqs: [
      {
        q: "Does the recipient need to install anything?",
        a: "No. A browser is enough to open the complete link. The recipient does not need a Sotto account.",
      },
      {
        q: "What if the recipient opens the link again later?",
        a: "Opening the page does not use the view. Retrieving the encrypted payload can. Once the view is used, a new page cannot fetch it again. A saved copy or screenshot can outlast the link.",
      },
      {
        q: "Can I add a passphrase on top?",
        a: "Yes. Use `--passphrase` and share it separately. If the recipient mistypes it, keep the page open for a [local retry](/one-time-secret-links).",
      },
      {
        q: "How do I cancel a link?",
        a: "Use `sotto shares ls` to find its public token, then `sotto shares revoke <token>`. If the password may already have been seen, reset it immediately.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md",
    ],
    closingTitle: "For a shared service account",
    closingBody: "Give each person their own login where possible. If the service only offers a shared credential, [choose an access method](/share-secrets-securely) and assign someone to change the password when team membership changes.",
  },
  {
    slug: "self-hosted-secret-management",
    topic: "Deployment",
    updated: "2026-12-29",
    navLabel: "Self-hosting",
    tabTitle: "Self-Hosted Secret Manager with Docker Compose | Sotto",
    description:
      "Deploy Sotto with Docker Compose, configure the GitHub callback, distinguish liveness from database readiness and rehearse a restore in a scratch database.",
    keywords: [
      "self-hosted secret manager",
      "self-hosted secret management",
      "docker secret manager",
      "open-source secret server",
      "sotto",
    ],
    h1: "Self-host Sotto with Docker Compose",
    lead: "The Sotto stack runs the API, PostgreSQL and Caddy on one host. You operate DNS, TLS, updates, backups and recovery. If one developer just needs an offline vault, the [local CLI](/cli-secret-manager) works without a server.",
    quickFacts: [
      {
        label: "Network",
        value: "Point your chosen domain at the host. Allow TCP ports 80 and 443. HTTP/3 also uses UDP 443.",
      },
      {
        label: "Identity",
        value: "Register the GitHub OAuth callback as `https://secrets.example.com/auth/github/callback`, replacing the example host.",
      },
      {
        label: "First check",
        value: "`GET /health/ready` checks database access. A successful `GET /health` only tells you that the process is running.",
      },
    ],
    ctaSecondary: { label: "Open-source secret manager", href: "/open-source-secret-manager" },
    stepsTitle: "Bring up a fresh instance",
    steps: [
      {
        head: "Prepare the host.",
        body: "Install Docker with Compose. Confirm DNS resolves and register the OAuth application for that exact hostname. Start from the [deployment runbook](https://github.com/getsotto/sotto/blob/v0.16.0/deploy/README.md#first-deployment) for the release you are using.",
      },
      {
        head: "Configure the deployment.",
        body: "In a fresh checkout, copy `deploy/.env.example` to `deploy/.env`. Set the domain, a generated database password and the OAuth credentials. Keep the file private, check the image references and keep `SOTTO_DEPLOYMENT_MODE=self_hosted`.",
      },
      {
        head: "Start and verify.",
        body: "Run the commands below from the checkout root. Substitute your hostname in the probes. Expect `ok` from both endpoints, then verify the mode at `/server/info` and test signing in with a disposable account.",
      },
    ],
    terminal: [
      { text: "cd deploy", kind: "cmd" },
      { text: "docker compose -f docker-compose.prod.yml pull", kind: "cmd" },
      { text: "docker compose -f docker-compose.prod.yml up -d", kind: "cmd" },
      { text: "curl -fsS https://secrets.example.com/health", kind: "cmd" },
      { text: "curl -fsS https://secrets.example.com/health/ready", kind: "cmd" },
    ],
    comparison: {
      title: "Interpret the first probes",
      columns: ["Observation", "What it tells you", "Next check"],
      rows: [
        ["Both return `200 ok`", "The process can reach its database.", "Verify the OAuth callback and a test sync."],
        [
          "`/health` works and readiness returns `503 unavailable`",
          "The process is up but cannot serve a ready request.",
          "Check PostgreSQL health, connection settings and reachability.",
        ],
        [
          "Neither responds",
          "The client has no usable HTTP response.",
          "Check DNS, firewall rules, TLS and container status.",
        ],
      ],
    },
    example: {
      title: "Prove you can restore a backup",
      language: "sh",
      code: "createdb restored &&\n  pg_restore --exit-on-error --no-owner --no-privileges -d restored backup.dump &&\n  scripts/check-restore --database-url postgres://localhost/restored",
      note: "Run from the repository root on a separate, isolated machine using a local scratch PostgreSQL instance. Confirm all three commands target that same disposable instance. Use a trusted archive from your own installation and protect the restored data. Listing an archive alone cannot prove recovery.",
    },
    faqs: [
      {
        q: "What leaves my box?",
        a: "GitHub handles OAuth and Caddy contacts certificate services. Review outbound traffic, telemetry settings and backup destinations in the deployment you operate. Self-hosting still involves those operational choices.",
      },
      {
        q: "What do I need?",
        a: "A domain, a host running Docker Compose, a GitHub OAuth app, a plan for updates and an encrypted off-host backup you can restore. The [open-source edition](/open-source-secret-manager) has no Sotto licence fee. Infrastructure remains your responsibility.",
      },
      {
        q: "Who can read my secrets?",
        a: "Authorised clients decrypt the values. The server handles ciphertext and metadata, including account identities and grants. A compromised client or modified browser application can expose plaintext. Review the threat model before relying on the deployment.",
      },
      {
        q: "What does the restore check prove?",
        a: "The checker compares the restored schema with the repository’s migrations and checks for expected records. A local rehearsal with a synthetic PostgreSQL 16 archive passed with one user and one organisation. Empty user data failed the check. This exercise covers the database only.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/deploy/README.md#restore-verification",
      "https://github.com/getsotto/sotto/blob/v0.16.0/scripts/check-restore",
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
    ],
    closingTitle: "Test recovery before onboarding a team",
    closingBody: "Record the backup age, time taken to recover and test sign-in result. Rehearse again after upgrades. [Compare deployment options](/compare-secret-managers) if your team cannot own that work.",
  },
  {
    slug: "open-source-secret-manager",
    topic: "Deployment",
    updated: "2026-12-29",
    navLabel: "Open-source secret manager",
    tabTitle: "Open-Source Secret Manager for Developer Teams | Sotto",
    description:
      "Evaluate Sotto’s Apache-2.0 CLI and server. Compare local, self-hosted and Cloud operation, check a release and see what metadata the server can read.",
    keywords: [
      "open source secret manager",
      "open-source secret manager",
      "zero-knowledge secret manager",
      "encrypted secret manager",
      "sotto secret manager",
      "getsotto",
    ],
    h1: "Evaluate Sotto as an open-source secret manager",
    lead: "Sotto is an Apache-2.0 secret manager for developers. It encrypts secret names and values on the client. Run it locally, sync through a server you operate or use Sotto Cloud. The project is pre-1.0 and has not had an independent cryptographic audit.",
    quickFacts: [
      {
        label: "Code to inspect",
        value: "The native CLI and browser WebAssembly vault share the Rust `sotto-core` library.",
      },
      {
        label: "Data boundary",
        value: "Servers store encrypted records alongside metadata such as identity, grants and timestamps.",
      },
      {
        label: "Suitable trial",
        value: "Use synthetic data in an isolated development project. Keep critical production credentials in an appropriately audited system.",
      },
    ],
    ctaSecondary: { label: "Compare secret managers", href: "/compare-secret-managers" },
    stepsTitle: "Check the release you intend to use",
    steps: [
      {
        head: "Identify the build.",
        body: "Choose a tagged [release](https://github.com/getsotto/sotto/releases/tag/v0.16.0) for your platform. Download the archive, its signature material and checksums. Follow the [verification procedure](https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md#verifying-releases) before installing.",
      },
      {
        head: "Read the trust assumptions.",
        body: "Compare the tagged threat model with your rules for devices, recovery and sharing. A verified release binds an artefact to its publisher. It cannot establish that the software has no flaws.",
      },
      {
        head: "Exercise the local CLI.",
        body: "Check the installed version. In a disposable project, try the [local injection example](/cli-secret-manager), then test a second user’s access with a [team environment](/share-env-files) if you need sync.",
      },
    ],
    terminal: [
      { text: "sotto --version", kind: "cmd" },
      { text: "sotto 0.16.0", kind: "value" },
    ],
    comparison: {
      title: "Choose who operates the vault",
      columns: ["Mode", "What you operate", "When to try it"],
      rows: [
        [
          "Local CLI",
          "The device, vault and recovery material",
          "Offline development or a [dotenv migration](/dotenv-alternative)",
        ],
        [
          "[Self-hosted](/self-hosted-secret-management)",
          "The devices, server, database, updates and backups",
          "Your team has an operator and wants its own sync service",
        ],
        [
          "Sotto Cloud",
          "Your devices, permissions and account recovery",
          "You want managed sync and have checked [current pricing](/#pricing)",
        ],
      ],
    },
    faqs: [
      {
        q: "Has Sotto had a third-party cryptographic audit?",
        a: "No. The source, tests, signed releases and security policy give reviewers evidence to inspect. A third-party cryptographic audit remains outstanding.",
      },
      {
        q: "What metadata can the server still see?",
        a: "Account identifiers, the sharing graph, approximate record sizes, revisions and timestamps. The browser also downloads its client code from the operator, so consider how much you trust that delivery path.",
      },
      {
        q: "How does team access work in a zero-knowledge secret manager?",
        a: "A grant gives each authorised member an encrypted copy of the environment key. The client uses its local key material to open it. Revoking future access cannot erase a value a former member has already saved.",
      },
      {
        q: "Is Sotto free to use?",
        a: "The local and self-hosted software is available under Apache-2.0. Budget for infrastructure and administration if you host it. Sotto Cloud has separate commercial terms.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md",
    ],
    closingTitle: "Test your most sensitive workflow",
    closingBody: "Check how [CI tokens](/ci-cd-secret-manager) and [approved agent tasks](/ai-agent-secrets) handle credentials, then [compare the alternatives](/compare-secret-managers) against your operational and audit requirements.",
  },
  {
    slug: "cli-secret-manager",
    topic: "Local development",
    updated: "2026-12-30",
    navLabel: "CLI secret manager",
    tabTitle: "CLI Secret Manager for Local Development | Sotto",
    description:
      "Set a secret at a hidden prompt, test child-process injection without printing its value and switch environments with the Sotto CLI on your own machine.",
    keywords: [
      "cli secret manager",
      "command line secret manager",
      "terminal secret manager",
      "developer secret manager",
      "sotto cli",
    ],
    h1: "Run a local app with a CLI secret manager",
    lead: "Sotto can store secrets locally and start a command with the selected values in its environment. You can try it offline without a server account. The launched program and its descendants can read the values, so choose the command carefully.",
    quickFacts: [
      { label: "First project", value: "`sotto init` creates `dev`, `staging` and `prod`, with `dev` selected." },
      {
        label: "Input",
        value: "`sotto set DEMO_KEY` takes the value at a hidden prompt. The command in your shell history contains only the name.",
      },
      {
        label: "Scope",
        value: "`sotto run` changes the child environment. Your parent shell keeps its original variables.",
      },
    ],
    ctaSecondary: { label: "Dotenv alternative", href: "/dotenv-alternative" },
    stepsTitle: "Verify injection without displaying a value",
    steps: [
      {
        head: "Install and initialise.",
        body: "Follow the [installation instructions](/#install). In a new directory run `sotto init`, choose a master password and store the Emergency Kit privately.",
      },
      {
        head: "Add a disposable value.",
        body: "Run `sotto set DEMO_KEY` and type `demo-only` at the prompt. Start with both `DEMO_KEY` and `SOTTO_TOKEN` unset. An inherited value can make the check pass and a machine token selects its own environment.",
      },
      {
        head: "Check the child process.",
        body: "In a POSIX shell run the command below. The child prints `present` when it receives a non-empty value. Single quotes keep the parent shell from expanding the variable first.",
      },
    ],
    terminal: [
      { text: "sotto init", kind: "cmd" },
      { text: "sotto set DEMO_KEY", kind: "cmd" },
      { text: "sotto run -- sh -c 'test -n \"$DEMO_KEY\" && echo present'", kind: "cmd" },
      { text: "present", kind: "value" },
    ],
    example: {
      title: "Check a staging environment before launch",
      language: "sh",
      code: "(\n  unset SOTTO_TOKEN &&\n    sotto check --env staging .env.example &&\n    sotto run --env staging -- npm start\n)",
      note: "Use a reviewed `.env.example` and a Node app with a start script. The subshell clears a machine token for this check and launch only. A missing name stops the launch. A present name can still hold a wrong or expired value. If staging lacks one setting, [compare it with dev and copy just that name](/compare-and-copy-environments).",
    },
    faqs: [
      {
        q: "Which operating systems does the Sotto CLI support?",
        a: "Release builds cover macOS on Intel and Apple Silicon, Linux on x86_64 and ARM64, and Windows x86_64. The `sh` example needs a POSIX shell. On Windows you can run a program directly with `sotto run -- npm start`.",
      },
      {
        q: "Does the CLI work offline without an account?",
        a: "Yes. Local commands use the vault on your device. Sign in when you want to sync, [share an environment](/share-env-files) or create a link.",
      },
      {
        q: "Why did a command see a value I had already set?",
        a: "The child inherits unrelated variables. When a vault name collides with a parent variable, Sotto replaces it for that child and warns on stderr. Put `--env` before `--` to select a different environment for one run.",
      },
      {
        q: "Does Sotto support shell completions and an interactive view?",
        a: "Run `sotto completions zsh` for a Zsh completion script, or select your shell as described in the README. In an initialised project, run `sotto` in an interactive terminal. Select a setting and press `h` to [inspect and restore a previous version](/restore-sotto-secret-version).",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#quick-start",
      "https://github.com/getsotto/sotto/blob/v0.16.0/CLI-SCRIPTING.md",
    ],
    closingTitle: "Choose the next step",
    closingBody: "[Import existing dotenv files](/dotenv-alternative) for a local application. For unattended work, choose a [machine token for CI](/ci-cd-secret-manager) or a [reviewed task for a coding agent](/ai-agent-secrets).",
  },
  {
    slug: "dotenv-alternative",
    topic: "Local development",
    updated: "2026-12-30",
    navLabel: "Dotenv alternative",
    tabTitle: "An Encrypted .env Alternative with a Migration Example | Sotto",
    description:
      "Import a .env file into an encrypted local vault, see which values change, test the result and recover from an interrupted import before syncing.",
    keywords: [
      "dotenv alternative",
      "env file manager",
      "encrypted .env",
      "environment variable manager",
      "manage .env files",
      "sotto",
    ],
    h1: "Move from a .env file to an encrypted vault",
    lead: "If your application reads environment variables, you can keep that interface. Import the file once, check the names and run the application through Sotto. The original file stays on disk until you deal with it.",
    quickFacts: [
      {
        label: "Scope",
        value: "`sotto import --env staging .env.staging` changes staging locally. It leaves the default environment alone.",
      },
      {
        label: "Merge",
        value: "Matching names get new values. New names are added. Existing names missing from the file stay in the vault.",
      },
      {
        label: "Sync",
        value: "A separate `sotto push --env staging` publishes the encrypted changes after login.",
      },
    ],
    ctaSecondary: { label: "Share .env files", href: "/share-env-files" },
    stepsTitle: "Try the migration with sample data",
    steps: [
      {
        head: "Prepare a scratch project.",
        body: "Use a disposable `acme-api` directory with the Sotto CLI installed. Initialise a project with `sotto init` and save the Emergency Kit privately. Set `API_URL` and `REGION` in staging with `sotto set NAME --env staging`, using made-up values.",
      },
      {
        head: "Create the input.",
        body: "Save the two sample assignments below in `.env.staging`. Check the path before you import. Review `sotto import --help` if your current dotenv loader expands variables or interprets quotes.",
      },
      {
        head: "Inspect the result.",
        body: "Run the import, list the names and use the [CLI to run your app](/cli-secret-manager) against staging. [Verify the merge in Python](/import-dotenv-into-sotto) before pushing or retiring the plaintext file.",
      },
    ],
    terminal: [
      { text: "sotto import --env staging .env.staging", kind: "cmd" },
      { text: "imported 2 secret(s) into acme-api (staging)", kind: "dim" },
      { text: "sotto ls --env staging", kind: "cmd" },
    ],
    comparison: {
      title: "What the import changes",
      columns: ["Name", "Before", "After"],
      rows: [
        ["`API_URL`", "An old URL", "`https://staging.example.test`"],
        ["`FEATURE_FLAG`", "Absent", "`on`"],
        ["`REGION`", "Already set", "Previous value retained"],
      ],
    },
    example: {
      title: "Sample .env.staging",
      language: "dotenv",
      code: "API_URL=https://staging.example.test\nFEATURE_FLAG=on",
      note: "These values are deliberately synthetic. The command output above assumes the project is named `acme-api`. The merge behaviour is covered by the [CLI import tests](https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/main.rs).",
    },
    faqs: [
      {
        q: "Do I have to change my application code to stop using .env?",
        a: "If the app reads the process environment, start it with `sotto run --env staging -- npm start` or its usual launch command. For local staging, use a shell without `SOTTO_TOKEN`. A loader that requires a physical file or overrides existing variables may need reconfiguring.",
      },
      {
        q: "What if the import fails halfway through?",
        a: "A parse error writes nothing. A write failure can leave earlier entries in place. Run `sotto ls --env staging`, check the intended source and correct the failure before importing again. Only previously pushed versions have server history.",
      },
      {
        q: "Can I still export a .env file if another tool expects one?",
        a: "Yes. `sotto export --format dotenv` produces plaintext and requires `--reveal` to display it in a terminal. Keep the output out of shared logs, Git and build artefacts.",
      },
      {
        q: "Is sotto.toml safe to commit to Git?",
        a: "It records project and environment metadata. Review those identifiers before committing. It contains no secret values and grants no access. Use `sotto env template` for a blank example file.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#import-a-dotenv-file",
      "https://github.com/getsotto/sotto/blob/v0.16.0/CLI-SCRIPTING.md",
    ],
    closingTitle: "Check the handover",
    closingBody: "Use `sotto check .env.example --env staging` with a reviewed template. Once the app works and you have a recovery plan, remove redundant plaintext copies and [share the environment with teammates](/share-env-files).",
  },
  {
    slug: "import-dotenv-into-sotto",
    topic: "Local development",
    updated: "2026-12-30",
    navLabel: "Import a .env file",
    tabTitle: "Import a .env File into Sotto and Verify the Merge",
    description:
      "Try a broken .env file, check which staging values change in Sotto and verify the result in Python. See what happens when you import the same file twice.",
    keywords: ["sotto import", "import .env file", "dotenv merge", "staging environment"],
    h1: "Import a .env file and verify what changed",
    lead: "A Sotto import adds new names and replaces matching values. It keeps entries you leave out. Try a deliberately broken file first, then use a small Python check to prove which four values reach your application.",
    quickFacts: [
      { label: "Tested with", value: "Sotto v0.16.0 and Python 3.12 on Ubuntu 24.04 ARM64. This exercise works offline." },
      { label: "Destination", value: "Only the local `staging` environment changes. The default stays `dev`. The source file remains on disk." },
      { label: "Repeat imports", value: "Importing the same three assignments again created three more versions, even though their values stayed the same." },
    ],
    ctaSecondary: { label: "Compare dotenv options", href: "/dotenv-alternative" },
    stepsTitle: "Check a failed import before the real one",
    steps: [
      {
        head: "Start with a clean project.",
        body: "Use the [Sotto CLI](/cli-secret-manager) in an empty directory under a disposable OS user with an unlocked keyring. Run the commands below individually. Keep the Emergency Kit private. Use only the sample values.",
      },
      {
        head: "Set two staging values.",
        body: "Give `API_URL` an old address and set `REGION` to `west`. The good file will change the address and omit the region. Leave the default environment alone.",
      },
      {
        head: "Try a bad second line.",
        body: "The first assignment in `bad.env` is valid. The second has no equals sign. Expect the import to exit 1. List staging again. Stop if it contains anything other than `API_URL` and `REGION`.",
      },
    ],
    terminal: [
      { text: "sotto init --name guide-proof --env dev", kind: "cmd" },
      { text: "sotto unlock", kind: "cmd" },
      { text: "printf '%s' 'https://old.example.test' | sotto set API_URL --env staging --stdin", kind: "cmd" },
      { text: "printf '%s' 'west' | sotto set REGION --env staging --stdin", kind: "cmd" },
      { text: "printf '%s\\n' 'MUST_NOT_EXIST=first' 'BROKEN LINE WITHOUT ASSIGNMENT' > bad.env", kind: "cmd" },
      { text: "sotto import --env staging bad.env", kind: "cmd" },
      { text: "sotto ls --env staging --json", kind: "cmd" },
    ],
    comparison: {
      title: "What to expect in staging",
      intro: "The version numbers below are from a fresh project. The final column shows the effect of running the same valid import a second time.",
      columns: ["Name", "Before", "First import", "Repeat"],
      rows: [
        ["`API_URL`", "Old URL, v1", "Staging URL, v2", "v3"],
        ["`REGION`", "west, v1", "west, v1", "v1"],
        ["`FEATURE_FLAG`", "Absent", "on, v1", "v2"],
        ["`RETRIES`", "Absent", "2, v1", "v2"],
      ],
    },
    example: {
      title: "Import three assignments and check four values",
      language: "sh",
      code: `sh -eu <<'CHECK'
unset SOTTO_TOKEN API_URL REGION FEATURE_FLAG RETRIES MUST_NOT_EXIST
cat > .env.staging <<'ENV'
API_URL=https://staging.example.test
FEATURE_FLAG=on
RETRIES=2
ENV
sotto import --env staging .env.staging
sotto ls --env staging --json
sotto ls --json
sotto run --env staging -- python3 - <<'PY'
import os

expected = {
    "API_URL": "https://staging.example.test",
    "REGION": "west",
    "FEATURE_FLAG": "on",
    "RETRIES": "2",
}
ok = all(os.environ.get(k) == v for k, v in expected.items())
if not ok or "MUST_NOT_EXIST" in os.environ:
    raise SystemExit("Staging check failed")
print("Staging values match")
PY
CHECK`,
      note: "Use the same disposable directory. The first list should contain four names and the second should be empty. The block stops if any command fails. Look for `Staging values match` without printing any values. To try the repeat, run just the import again and inspect the entry histories with `h` in the [local dashboard](https://github.com/getsotto/sotto/blob/v0.16.0/LOCAL-HISTORY.md).",
    },
    faqs: [
      {
        q: "Can I safely retry a failed import?",
        a: "A parse error left both original entries untouched in this test. A storage failure can leave earlier writes in place. Check names and values before retrying. Each assignment you replay can create another version. If you overwrote a setting, [check its local history](/restore-sotto-secret-version) on the device that ran the import.",
      },
      {
        q: "Why does Sotto reject a name such as service.url?",
        a: "Start with an ASCII letter or an underscore, then use letters, digits or underscores. For example, `SERVICE_URL` is valid. Check the name your application expects before changing it.",
      },
      {
        q: "Does Sotto expand variables or remove inline comments?",
        a: "The v0.16.0 parser treats dollar signs and inline hash characters as part of the value. Test a sample first if your [existing dotenv loader](/dotenv-alternative) interprets them differently.",
      },
      {
        q: "Does importing a file share it with my team?",
        a: "No. Syncing requires a separate push to a configured server. Keep this exercise local. For a real project, [check team access](/share-env-files) before publishing a change.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/dotenv.rs",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/main.rs#L3923-L4090",
      "https://github.com/getsotto/sotto/blob/v0.16.0/LOCAL-HISTORY.md",
    ],
    closingTitle: "Finish the test",
    closingBody: "Run `sotto lock` and discard the disposable session. For a real migration, check how your application loads its configuration and confirm a recovery path before removing redundant plaintext copies.",
  },
  {
    slug: "compare-and-copy-environments",
    topic: "Local development",
    updated: "2026-12-30",
    navLabel: "Compare dev and staging",
    tabTitle: "Compare Environments and Copy One Variable | Sotto",
    description:
      "Compare environment variables without displaying their values. Preview a single change with Sotto and keep the staging database setting intact.",
    keywords: ["compare environment variables", "dev and staging", "sotto env diff", "sotto env copy"],
    h1: "Copy one variable from dev to staging",
    lead: "Staging needs a new banner setting, but it already points to the right database. Use `sotto env diff dev staging` to see which variables differ. Preview the copy with `--only FEATURE_BANNER` and keep that same filter when you confirm.",
    quickFacts: [
      { label: "Direction", value: "The first environment is the source. The second receives the change." },
      { label: "Visibility", value: "The comparison shows names and change markers. Values stay hidden unless you add `--reveal`. Treat the names as private too." },
      { label: "Scope", value: "The copy changes your local staging vault. Syncing to a team is a separate step." },
    ],
    ctaSecondary: { label: "Set up the CLI", href: "/cli-secret-manager" },
    stepsTitle: "Preview one change in a disposable project",
    steps: [
      {
        head: "Start with empty environments.",
        body: "Use the [Sotto CLI](/cli-secret-manager) in a new directory under a disposable OS account with an unlocked keyring. Run one command at a time, omitting the `$` prompt. Stop on any error and keep your Emergency Kit private.",
      },
      {
        head: "Give each environment its own database setting.",
        body: "These commands use invented values. Use only these samples in the shell, since the commands can appear in its history. Put `FEATURE_BANNER` in dev and `REGION` in staging.",
      },
      {
        head: "Read the plan before writing.",
        body: "A full `sotto env copy dev staging` preview lists both `create FEATURE_BANNER` and `update DATABASE_URL`. The filtered preview below should list only `create FEATURE_BANNER`. Stop if your plan differs.",
      },
    ],
    terminal: [
      { text: "sotto init --name guide-proof --env dev", kind: "cmd" },
      { text: "sotto unlock", kind: "cmd" },
      { text: "printf '%s' 'shared-preview' | sotto set FEATURE_BANNER --env dev --stdin", kind: "cmd" },
      { text: "printf '%s' 'development-only' | sotto set DATABASE_URL --env dev --stdin", kind: "cmd" },
      { text: "printf '%s' 'staging-only' | sotto set DATABASE_URL --env staging --stdin", kind: "cmd" },
      { text: "printf '%s' 'west' | sotto set REGION --env staging --stdin", kind: "cmd" },
      { text: "sotto env diff dev staging --differences-only", kind: "cmd" },
      { text: "! DATABASE_URL  (differs)", kind: "dim" },
      { text: "< FEATURE_BANNER  (only in dev)", kind: "dim" },
      { text: "> REGION  (only in staging)", kind: "dim" },
      { text: "sotto env copy dev staging --only FEATURE_BANNER", kind: "cmd" },
      { text: "create FEATURE_BANNER", kind: "value" },
    ],
    comparison: {
      title: "How to read the differences",
      intro: "With `--differences-only`, matching entries disappear from the comparison. Here is what changes when you confirm the selected copy.",
      columns: ["Name", "Before", "After"],
      rows: [
        ["`FEATURE_BANNER`", "`<` Only in dev", "Matches in both environments and disappears from the diff"],
        ["`DATABASE_URL`", "`!` Values differ", "Still different. Staging keeps its own value"],
        ["`REGION`", "`>` Only in staging", "Still present only in staging"],
      ],
    },
    example: {
      title: "Apply the reviewed change and compare again",
      language: "sh",
      code: "sotto env copy dev staging --only FEATURE_BANNER --confirm &&\nsotto env diff dev staging --differences-only",
      note: "The second command runs only after the copy succeeds. Expect two differences, `DATABASE_URL` and `REGION`. The preview does not reserve a value. If either environment has changed, preview again before you confirm.",
    },
    faqs: [
      {
        q: "Does a successful diff mean the environments match?",
        a: "No. The comparison in this example exits 0 both before and after the copy. Read the markers and the difference count to decide whether the remaining changes are intentional.",
      },
      {
        q: "Can I check for missing names without saving a .env file?",
        a: "In Bash, run `(set -o pipefail && sotto env template --env dev | sotto check --stdin --env staging --json)`. The template contains blank assignments. Before the copy the check lists `FEATURE_BANNER` as missing and exits 1. Afterwards the missing list is empty and the check exits 0. It accepts extra names and different values. If either command fails, inspect the error before acting.",
      },
      {
        q: "What if staging already has that name?",
        a: "The preview shows an update when the selected value differs. Confirming replaces it. Repeating the same copy with matching values added no version in this exercise. A missing source name caused the command to fail without writing.",
      },
      {
        q: "How do I share the change?",
        a: "Leave this exercise local. In a real shared project, check the project and review all pending staging changes before running `sotto push --env staging`. The copy’s `--only` filter applies to the local copy. A push can include other pending changes.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#environments",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/commands.rs#L589-L665",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/main.rs#L3082-L3182",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/main.rs#L3792-L3846",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/remote/sync.rs#L79-L124",
    ],
    closingTitle: "Check what the application receives",
    closingBody: "This exercise used Sotto v0.16.0 on Ubuntu 24.04 ARM64. [Test a local process](/cli-secret-manager) to check that your app can use its settings. For a deployment runner, [check a reviewed template in CI](/ci-cd-secret-manager).",
  },
  {
    slug: "restore-sotto-secret-version",
    topic: "Local development",
    updated: "2026-12-30",
    navLabel: "Restore a secret version",
    tabTitle: "Restore a Previous Secret Version in Sotto",
    description:
      "Recover an overwritten setting from the local dashboard or server history. See why a version can be missing, check the result privately and decide when to push.",
    keywords: ["sotto rollback", "sotto history", "restore a secret version", "local secret history"],
    h1: "How to restore a previous secret in Sotto",
    lead: "If you never pushed the version you need, start on the device where you edited it. Run `sotto`, select the setting and press `h` for local history. For a version you pushed, use `sotto history` and `sotto rollback`. Both routes save a new local version. The server changes only when you push.",
    quickFacts: [
      { label: "Before restoring", value: "Check the project, environment and name. In the history window, `Enter` or `b` restores the highlighted row immediately, without asking again." },
      { label: "Cancel", value: "Press `Esc` or `q` in history to leave without changing anything. Values start hidden." },
      { label: "Missing version", value: "We made three edits and pushed only the first and third in a separate sync test. The server listed versions 3 and 1." },
    ],
    ctaSecondary: { label: "Set up the CLI", href: "/cli-secret-manager" },
    stepsTitle: "Undo an edit offline",
    steps: [
      {
        head: "Use a disposable project.",
        body: "Start in a new directory under a disposable OS account with an unlocked keyring and the [Sotto CLI](/cli-secret-manager). Use only the invented values below. Shell history may retain the commands. Keep the Emergency Kit private.",
      },
      {
        head: "Make three edits.",
        body: "Run each command below separately, without the `$` prompt. Stop on any error. Each write changes the same name in `dev`. The final command opens the dashboard. Check that you see `dev` and `FEATURE_BANNER`.",
      },
      {
        head: "Restore the first version.",
        body: "Select `FEATURE_BANNER`, press `h` and check that the latest row is `v3`. Move down to `v1` with the arrow keys. Press `Enter` once to restore it. Look for `saved as v4`, then press `q` to quit the dashboard.",
      },
    ],
    terminal: [
      { text: "sotto init --name guide-proof --env dev", kind: "cmd" },
      { text: "sotto unlock", kind: "cmd" },
      { text: "printf '%s' 'blue-sample' | sotto set FEATURE_BANNER --env dev --stdin", kind: "cmd" },
      { text: "printf '%s' 'unsent-sample' | sotto set FEATURE_BANNER --env dev --stdin", kind: "cmd" },
      { text: "printf '%s' 'amber-sample' | sotto set FEATURE_BANNER --env dev --stdin", kind: "cmd" },
      { text: "sotto", kind: "cmd" },
    ],
    comparison: {
      title: "What should change on this device?",
      intro: "The version numbers assume a new project. Keep this exercise offline.",
      columns: ["Action", "Current version", "What the application receives"],
      rows: [
        ["Make the three edits", "3", "The third sample"],
        ["Highlight v1 and cancel", "3", "The third sample"],
        ["Restore v1", "4", "The first sample"],
        ["Then restore v2, if you choose", "5", "The second sample"],
      ],
    },
    example: {
      title: "Check version 4 without printing its value",
      language: "sh",
      code: "(\n  unset SOTTO_TOKEN FEATURE_BANNER &&\n    sotto run --env dev -- sh -c 'test \"$FEATURE_BANNER\" = blue-sample && echo restored'\n)",
      note: "Run this in the same directory after restoring v1. The check prints `restored` and exits 0 only for the first sample. The subshell clears any inherited sample and machine token for this command. Otherwise `SOTTO_TOKEN` makes `sotto run` use the token’s environment. Your own shell stays unchanged. To try the last row of the table, reopen history after the check. The earlier versions are still there.",
    },
    faqs: [
      {
        q: "How do I roll back a version I pushed?",
        a: "Use a separate synced project and a clean shell without `SOTTO_SERVER` or `SOTTO_TOKEN`. Confirm the server you logged into, unlock the store and check the environment. Preserve any unsynced changes first. Run `sotto pull --env dev`, then `sotto --env dev history FEATURE_BANNER --json`. Check the version numbers and readability without displaying values. If version 1 is the one you need and is readable, run `sotto --env dev rollback FEATURE_BANNER 1`. Omit the `v` prefix.",
      },
      {
        q: "Why does the server skip a version?",
        a: "The server only has the versions it received. Asking it for the missing v2 left v3 untouched. The original device could still restore the intermediate edit from local history. Pushing the latest value cannot recreate an earlier edit.",
      },
      {
        q: "How do I confirm the restore reached the server?",
        a: "Check the result locally and review all pending changes before running `sotto push --env dev`. A push can include other settings. Run the history command again. In our test the list changed from 3 and 1 to 4, 3 and 1. A second device pulled v4 and received the first sample. The other setting was unchanged.",
      },
      {
        q: "Why can a push succeed without changing the server?",
        a: "If two devices both create v5, a successful push from the second device can leave the first device’s v5 on the server. In our test the two v5 values differed. Coordinate edits, check the latest server version and verify the result on a clean second device. Stop if you see an unexpected version or result.",
      },
      {
        q: "Will restoring an old API key make it valid again?",
        a: "Sotto restores the saved value. The provider controls whether it works. If the key was revoked or exposed, [replace the key](/share-api-keys-securely) and update the applications that use it.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/LOCAL-HISTORY.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#restore-an-earlier-secret-version",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/tui/events.rs#L76-L107",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/main.rs#L1003-L1014",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/remote/sync.rs#L258-L380",
      "https://github.com/getsotto/sotto/blob/v0.16.0/crates/cli/src/remote/sync.rs#L2313-L2385",
    ],
    closingTitle: "What we tested",
    closingBody: "We ran the local exercise with Sotto v0.16.0 on Ubuntu 24.04 ARM64. A separate test used the same release’s sync code, a local HTTP server and a temporary PostgreSQL database. Both used invented values. To check for changes across environments, [compare dev with staging](/compare-and-copy-environments).",
  },
  {
    slug: "ci-cd-secret-manager",
    topic: "Automation",
    updated: "2026-12-30",
    navLabel: "CI/CD secrets",
    tabTitle: "CI/CD Secret Manager for GitHub Actions | Sotto",
    description:
      "Check required secret names in GitHub Actions with a scoped machine token. See how to interpret a failed check and replace the token without logging values.",
    keywords: [
      "ci/cd secret manager",
      "github actions secret manager",
      "inject secrets in ci",
      "machine tokens",
      "devops secret manager",
      "sotto",
    ],
    h1: "Check CI/CD secrets in GitHub Actions",
    lead: "Use a dedicated Sotto environment for each trusted job. A machine token gives the runner read access to that environment. You can check which required names are missing before giving a deployment command any values.",
    quickFacts: [
      {
        label: "Inputs",
        value: "Set `SOTTO_SERVER` to the HTTPS origin and store `SOTTO_TOKEN` as a protected environment secret in GitHub.",
      },
      {
        label: "Scope",
        value: "The token fixes the environment. Keep it out of jobs that run untrusted pull request code.",
      },
      {
        label: "Output",
        value: "The check compares names only. Extra entries are allowed. A present value can still be expired or wrong.",
      },
    ],
    ctaSecondary: { label: "CLI secret manager", href: "/cli-secret-manager" },
    stepsTitle: "Prepare a protected job",
    steps: [
      {
        head: "Choose a small environment.",
        body: "Sign in and push the intended staging environment. For an organisation, an owner or admin can issue the token. Run the commands below in a private terminal and save the credential immediately. The listing only shows metadata.",
      },
      {
        head: "Set up the comparison.",
        body: "In GitHub, configure the job’s environment, its server variable and token secret. Commit a reviewed `.env.example` with blank entries such as `DEMO_API_KEY=`. Add the steps below after checkout in a trusted workflow.",
      },
      {
        head: "Check before deployment.",
        body: "Stop on a failed check. A missing name calls for an environment update. If the comparison produced no report, check the template, server, authorisation and expiry before retrying.",
      },
    ],
    terminal: [
      { text: "sotto --env staging token create --name github-ci --expires-in-days 30", kind: "cmd" },
      { text: "sotto --env staging token ls", kind: "cmd" },
    ],
    comparison: {
      title: "How to read the CLI result",
      columns: ["Standard output", "Exit", "Next step"],
      rows: [
        ["`{\"missing\":[]}`", "0", "Proceed to the next check."],
        ["`{\"missing\":[\"DEMO_API_KEY\"]}`", "1", "Add the missing name to the correct environment and push again."],
        ["No report", "Non-zero", "Investigate the operational error. An empty response cannot confirm success."],
      ],
    },
    example: {
      title: "GitHub Actions steps for a template check",
      language: "yaml",
      code: "- uses: getsotto/sotto-action@1a47b594c904fb636519939a86ae5591e9cb4739\n  id: setup\n  with:\n    sotto-version: v0.16.0\n- uses: getsotto/sotto-action/check@1a47b594c904fb636519939a86ae5591e9cb4739\n  with:\n    binary-path: ${{ steps.setup.outputs.binary-path }}\n    template: .env.example\n  env:\n    SOTTO_SERVER: ${{ vars.SOTTO_SERVER }}\n    SOTTO_TOKEN: ${{ secrets.SOTTO_TOKEN }}",
      note: "Both steps pin [Sotto Action v1.2.0](https://github.com/getsotto/sotto-action/tree/1a47b594c904fb636519939a86ae5591e9cb4739). Its Check action exposes `missing-count` for a valid comparison. For another runner, use `sotto check --machine .env.example --json` and interpret stdout as shown above.",
    },
    faqs: [
      {
        q: "Why does Sotto require SOTTO_SERVER in CI?",
        a: "Machine mode needs an explicit server. It ignores local vault defaults. Use `--machine` for a token-based check. A plain `sotto check` uses the local vault.",
      },
      {
        q: "Can a machine token read other environments or projects?",
        a: "The credential is scoped to one environment. The check reads names, but the same token can fetch values. Limit the job’s permissions and keep shell tracing and environment dumps switched off.",
      },
      {
        q: "Does this work with a self-hosted Sotto server?",
        a: "Yes. Use your [self-hosted origin](/self-hosted-secret-management) and an environment token issued there. Make sure the runner can reach it.",
      },
      {
        q: "How does a trusted step get the values?",
        a: "Provide the server and token only to that step and run `sotto run -- ./ci-task.sh` with a reviewed script. The child can read the decrypted environment. Use the [GitHub Actions smoke test](/sotto-github-actions) to distinguish an absent token from a refused request. For an agent choosing tasks interactively, review [local MCP approvals](/ai-agent-secrets).",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#github-actions",
      "https://github.com/getsotto/sotto/blob/v0.16.0/CLI-SCRIPTING.md#check-a-template-with-a-machine-token",
      "https://github.com/getsotto/sotto-action/blob/1a47b594c904fb636519939a86ae5591e9cb4739/check/action.yml",
    ],
    closingTitle: "Replace the token before it expires",
    closingBody: "Create a replacement, update the GitHub secret and confirm the job succeeds. Run `sotto --env staging token revoke <token-id>` with the previous ID. If a runner may have copied a value, [rotate the underlying API key](/share-api-keys-securely) too.",
  },
  {
    slug: "sotto-github-actions",
    topic: "Automation",
    updated: "2026-12-30",
    navLabel: "GitHub Actions smoke test",
    tabTitle: "Pass a Secret to Python in GitHub Actions with Sotto",
    description:
      "Run a GitHub Actions smoke test with a Sotto machine token. Tell a missing token from a refused request and verify a Python job gets a value without printing it.",
    keywords: ["Sotto GitHub Actions", "GitHub Actions secrets", "Python environment variables", "SOTTO_TOKEN"],
    h1: "Pass a Sotto secret to Python in GitHub Actions",
    lead: "A [template check](/ci-cd-secret-manager) confirms that a name exists. This smoke test goes further. It checks that a trusted Python process receives a non-empty value and that the machine token is absent from its environment.",
    quickFacts: [
      { label: "Test input", value: "A dedicated, synced Sotto environment called `smoke` with one harmless value named `PRESENT`. A machine token can read the whole environment." },
      { label: "Workflow", value: "Manual start on `main`, Ubuntu 24.04, Sotto Action v1.2.0 pinned by commit and CLI v0.16.0. The example runs without a checkout or a deployment script." },
      { label: "Success", value: "The check prints `Fixture passed`. It never displays the value or attempts to use it against a third-party service." },
    ],
    ctaSecondary: { label: "View the workflow", href: "https://github.com/getsotto/sotto/blob/29c9ac7a84fc470e1b7bd53c572c552481345a4a/examples/github-actions/sotto-smoke.yml" },
    stepsTitle: "Set up a protected test job",
    steps: [
      {
        head: "Prepare a test environment.",
        body: "Use a separate test project. Sign in, set `PRESENT` to a harmless non-empty value in `smoke` and sync it. As its owner or admin, run the commands below in a private terminal. Save the credential immediately and record its ID separately.",
      },
      {
        head: "Give GitHub the test token.",
        body: "Create a [GitHub environment](https://docs.github.com/en/actions/how-tos/deploy/configure-and-manage-deployments/manage-environments) called `sotto-smoke`. Restrict it to reviewed deployments from `main`. Add required reviewers where available. Save the credential as an environment secret named `SOTTO_TOKEN`.",
      },
      {
        head: "Review and run the example.",
        body: "Save the [complete workflow](https://github.com/getsotto/sotto/blob/29c9ac7a84fc470e1b7bd53c572c552481345a4a/examples/github-actions/sotto-smoke.yml) as `.github/workflows/sotto-smoke.yml`. It targets Sotto Cloud. For self-hosting, replace the origin with your trusted HTTPS server before using the token. Once merged, choose Actions, Check a Sotto test environment, Run workflow, then `main`.",
      },
    ],
    terminal: [
      { text: "sotto --env smoke token create --name actions-smoke --expires-in-days 1", kind: "cmd" },
      { text: "sotto --env smoke token ls", kind: "cmd" },
    ],
    comparison: {
      title: "Where the job stopped",
      intro: "The Bash step was exercised against a disposable service with synthetic credentials. On a rejected token, the service recorded HTTP 401. The runner showed the CLI message below.",
      columns: ["Observation", "Meaning", "Next check"],
      rows: [
        ["Job skipped", "The selected branch was outside the job rule.", "Choose the reviewed main branch."],
        ["Exit 9", "No non-empty token reached Bash. No request was sent.", "Check the GitHub environment and secret name."],
        ["`SOTTO_TOKEN was rejected`, exit 1", "The test service rejected the credential.", "Check the server address, expiry and revocation."],
        ["Python check fails", "The value is missing or empty, or the token reached Python.", "Check the selected environment and the wrapper."],
        ["`Fixture passed`", "The child saw a non-empty value without the token.", "Check any downstream integration separately."],
      ],
    },
    example: {
      title: "The Bash step inside the workflow",
      language: "sh",
      code: `set -euo pipefail
if [[ -z "\${SOTTO_TOKEN:-}" ]]; then
  echo "The protected environment has no SOTTO_TOKEN." >&2
  exit 9
fi
unset PRESENT
sotto run -- /usr/bin/env -u SOTTO_TOKEN -u SOTTO_SERVER /usr/bin/python3 -I - <<'PY'
import os
import sys
if "SOTTO_TOKEN" in os.environ or not os.environ.get("PRESENT"):
    sys.exit("The process did not receive the expected environment.")
print("Fixture passed")
PY`,
      note: "The step clears any previous `PRESENT` so a runner setting cannot produce a false pass. Sotto and the trusted `env` program handle the token. The wrapper removes `SOTTO_TOKEN` and `SOTTO_SERVER` from Python’s environment. It cannot isolate untrusted code.",
    },
    faqs: [
      {
        q: "Why is my GitHub Actions secret empty?",
        a: "An unset secret expression returns an empty string. Check that the job references `sotto-smoke` and the credential is available there. Keep untrusted pull requests away from this job. See [GitHub’s guide to secrets](https://docs.github.com/en/actions/how-tos/write-workflows/choose-what-workflows-do/use-secrets).",
      },
      {
        q: "Why use a dedicated Sotto environment?",
        a: "The token grants read access to every entry in its environment. The trusted process can see the values Sotto injects. Keep unrelated credentials out of the test and never take the server address from an untrusted input.",
      },
      {
        q: "Can a successful run prove that an API key still works?",
        a: "No. A revoked API key can still be a non-empty string. A separate provider-specific check is needed to establish that it is usable. Review [how to replace an exposed key](/share-api-keys-securely) if necessary.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/29c9ac7a84fc470e1b7bd53c572c552481345a4a/examples/github-actions/sotto-smoke.yml",
      "https://github.com/getsotto/sotto-action/blob/1a47b594c904fb636519939a86ae5591e9cb4739/action.yml",
      "https://github.com/getsotto/sotto/blob/v0.16.0/README.md#machine-tokens-and-ci",
    ],
    closingTitle: "Revoke the test token",
    closingBody: "Remove the GitHub environment secret. Use `sotto --env smoke token ls` to find the test entry and then `sotto --env smoke token revoke <token-id>` with its ID. Keep the credential itself out of command arguments.",
  },
  {
    slug: "ai-agent-secrets",
    topic: "Automation",
    updated: "2026-12-30",
    navLabel: "AI agent secrets",
    tabTitle: "Manage AI Agent Secrets with Local MCP Tasks | Sotto",
    description:
      "Set up a local MCP task with Sotto, test refusal before approval, run it with a disposable value and revoke access. Learn what the agent and child can see.",
    keywords: [
      "ai agent secrets",
      "mcp secret manager",
      "coding agent env secrets",
      "sotto mcp",
      "model context protocol secrets",
      "claude code cursor secrets",
    ],
    h1: "Give an AI coding agent an approved task",
    lead: "Sotto’s local MCP server lets an agent request a named task in a declared environment. It returns the outcome and withholds the program’s output. The program still gets the values it needs and can act on them, so reviewing its code is essential.",
    quickFacts: [
      {
        label: "Agent interface",
        value: "`list_tasks` shows task metadata. `run_task` accepts a task and environment. The interface has no arbitrary command field.",
      },
      {
        label: "Local approval",
        value: "A person reviews the executable, arguments, working directory and permissions for each permitted environment.",
      },
      {
        label: "Trust boundary",
        value: "Sotto does not sandbox the child. Files, network requests, logs and other side effects can expose data.",
      },
    ],
    ctaSecondary: { label: "CLI secret manager", href: "/cli-secret-manager" },
    stepsTitle: "Rehearse a refusal before granting access",
    steps: [
      {
        head: "Use a disposable project.",
        body: "Follow the [onboarding example](https://github.com/getsotto/sotto/blob/v0.16.0/examples/agent-onboarding/README.md) to copy the task declaration and Python fixture into a temporary directory with its own store. Set only the synthetic `SOTTO_ONBOARDING_FIXTURE` value in `dev`.",
      },
      {
        head: "Connect the host.",
        body: "From the example project, validate the manifest and generate the Codex settings. Review the paths and use the same disposable store in both processes. Configure the host for local `sotto mcp` over stdio. Never paste the vault password into host settings.",
      },
      {
        head: "Prove the refusal.",
        body: "Ask the agent to list tasks, then request `check-fixture` in `dev` before approving it. The request must fail without starting the program. With `include_reason` enabled, look for `approval_required`.",
      },
    ],
    terminal: [
      { text: "sotto task validate", kind: "cmd" },
      { text: "sotto task ls", kind: "cmd" },
      { text: "sotto agent setup codex", kind: "cmd" },
    ],
    example: {
      title: "Approve one reviewed fixture and withdraw access",
      language: "sh",
      code: "sotto unlock\nsotto task approve check-fixture --env dev\nsotto task run check-fixture --env dev\nsotto task approvals --env dev\nsotto task revoke check-fixture --env dev",
      note: "Pause before revoking to try the approved fixture through the host. Expect a successful result with exit code zero and no fixture value. After revoking, ask the host again. The task stays discoverable but execution should fail. Lock the vault and remove the disposable configuration.",
    },
    faqs: [
      {
        q: "Can an AI coding agent read my secret values through sotto mcp?",
        a: "The MCP tools expose task metadata and a structured result. Child stdout and stderr are withheld. An agent with direct terminal or file access may have other ways to retrieve data. Restrict the host’s permissions separately.",
      },
      {
        q: "Does Sotto sandbox the code executed by an approved task?",
        a: "No. Limit the environment to the values the task needs and review dependencies, scripts and network destinations. Run untrusted code in an isolated environment without credentials.",
      },
      {
        q: "What happens if a task declaration or executable changes?",
        a: "Review the changes and check the current approval before running again. An approval for an interpreter cannot establish that every script, dependency or remote resource it loads remains trustworthy.",
      },
      {
        q: "How do I audit or revoke approved agent tasks?",
        a: "Use `sotto task approvals --json` to inspect stored records. Revoke the task for its environment, then test refusal. A stored record alone does not establish permission to run right now. Revocation cannot undo earlier side effects.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/AGENT-WORKFLOWS.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/examples/agent-onboarding/README.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/scripts/agent-rehearsal.py",
    ],
    closingTitle: "Repeat the checks without real secrets",
    closingBody: "The [automated rehearsal](https://github.com/getsotto/sotto/blob/v0.16.0/examples/agent-onboarding/README.md#automated-rehearsal-without-a-vault) tests configuration, discovery and refusal without a live vault. [Try MCP Inspector](/sotto-mcp-setup) to check a complete approval and revocation cycle with disposable values. For unattended GitHub builds, follow the [CI token guide](/ci-cd-secret-manager).",
  },
  {
    slug: "sotto-mcp-setup",
    topic: "Automation",
    updated: "2026-12-30",
    navLabel: "MCP Inspector",
    tabTitle: "Test MCP Task Approvals with Sotto and MCP Inspector",
    description:
      "Use MCP Inspector to request a local Sotto task before approval, run it once and revoke it. Compare the exit codes when a task is visible but cannot run.",
    keywords: ["MCP Inspector CLI", "sotto mcp", "MCP task approval", "revoke agent access"],
    h1: "Test a Sotto task with MCP Inspector",
    lead: "A task can appear in a list even when the agent cannot run it. Use MCP Inspector to request the same task three times. Check the refusal, approve one reviewed command and prove that a fresh request fails after revocation.",
    quickFacts: [
      { label: "Tested setup", value: "Sotto v0.16.0, MCP Inspector 2.21.0, Node 26.15.0 and Python 3.12 on Ubuntu 24.04 ARM64. The connection uses local stdio." },
      { label: "Access", value: "The version 1 example inherits the parent environment and gets every value in `dev`. Use a disposable Linux session with no personal credentials." },
      { label: "Evidence", value: "Check `result.structuredContent`. An Inspector exit of 5 with `approval_required` means the task did not run. The task itself has no exit code in that case." },
    ],
    ctaSecondary: { label: "Agent permissions", href: "/ai-agent-secrets" },
    stepsTitle: "Prepare an isolated Linux session",
    steps: [
      {
        head: "Get the tools first.",
        body: "Use an empty, unlocked Secret Service keyring and a clean Bash session. Install [MCP Inspector](https://modelcontextprotocol.io/docs/tools/inspector) at version 2.21.0 with `mcp-inspector` on your path. Get the [v0.16.0 example](https://github.com/getsotto/sotto/tree/v0.16.0/examples/agent-onboarding), then disconnect the session from the network.",
      },
      {
        head: "Check the fixture.",
        body: "Start at the v0.16.0 repository root. Review `sotto.tasks.toml` and `check_fixture.py` in `examples/agent-onboarding`. The program checks one synthetic value without printing it. Run the commands below from that repository root. Keep the Emergency Kit private.",
      },
      {
        head: "Check the session.",
        body: "Confirm that `check-fixture` is the only task and that it targets `dev`. Keep this shell open. Inspector needs the same project, data directory, PATH and desktop bus as the CLI. Leave the session bus address out of shared logs.",
      },
    ],
    terminal: [
      { text: "umask 077", kind: "cmd" },
      { text: 'demo="$(mktemp -d)"', kind: "cmd" },
      { text: 'mkdir "$demo/project" "$demo/data"', kind: "cmd" },
      { text: 'cp examples/agent-onboarding/sotto.tasks.toml examples/agent-onboarding/check_fixture.py "$demo/project/"', kind: "cmd" },
      { text: 'cd "$demo/project"', kind: "cmd" },
      { text: "unset SOTTO_TOKEN SOTTO_PASSWORD SOTTO_SECRET_KEY", kind: "cmd" },
      { text: 'export SOTTO_DATA_DIR="$demo/data"', kind: "cmd" },
      { text: "sotto init --name guide-proof --env dev", kind: "cmd" },
      { text: "sotto unlock", kind: "cmd" },
      { text: "printf '%s' 'synthetic-onboarding' | sotto set SOTTO_ONBOARDING_FIXTURE --env dev --stdin", kind: "cmd" },
      { text: "sotto task validate", kind: "cmd" },
      { text: "sotto task ls", kind: "cmd" },
    ],
    comparison: {
      title: "Results from the same task in four fresh connections",
      columns: ["Request", "Inspector exit", "Task exit", "Result"],
      rows: [
        ["Run before approval", "5", "None", "`approval_required`"],
        ["Run after approval", "0", "0", "`completed`"],
        ["Run after revocation", "5", "None", "`approval_required`"],
        ["List after revocation", "0", "None", "Task still listed"],
      ],
    },
    example: {
      title: "List the task and request it before approval",
      language: "sh",
      code: `inspect_sotto_fixture() {
  mcp-inspector --cli "$(command -v sotto)" mcp \\
    -e "HOME=$HOME" -e "SOTTO_DATA_DIR=$SOTTO_DATA_DIR" \\
    -e "XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" \\
    -e "DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS" -e "PATH=$PATH" \\
    --method tools/call --tool-name "$1" --format json "\${@:2}"
}

inspect_sotto_fixture list_tasks
inspect_sotto_fixture run_task --tool-args-json \\
  '{"task":"check-fixture","environment":"dev","include_reason":true}'`,
      note: "Run this interactively in Bash. The last call should fail. Look for `approval_required` with a null exit code. If you see a missing project or connection error, fix the session first. Leave the task unapproved until you have seen the expected refusal.",
    },
    faqs: [
      {
        q: "How do I approve the task and verify a successful run?",
        a: "Run `sotto task approve check-fixture --env dev` in your terminal. Check the project root, Python executable, `check_fixture.py` argument, environment, inheritance and ten-second timeout. Read the script and its dependencies. Cancel if anything differs. After approval, repeat the final `run_task` command above and look for `completed` with exit code 0.",
      },
      {
        q: "How do I prove that revocation worked?",
        a: "Run `sotto task revoke check-fixture --env dev`. Repeat the same `run_task` call from the example. It should return `approval_required` again. Run `inspect_sotto_fixture list_tasks` to see that the task remains visible.",
      },
      {
        q: "Why does listing a tool work when running the task fails?",
        a: "MCP’s `tools/list` discovers tools. The example uses `tools/call` to invoke Sotto’s `list_tasks` and `run_task` separately. Only the second requests execution. A client that stops before sending it has yet to test Sotto’s permission check.",
      },
      {
        q: "Can the approved program read the value?",
        a: "Yes. The sample value was absent from Inspector’s replies but the approved Python process could read it. Review [the limits of local agent tasks](/ai-agent-secrets) before using a different program. Revocation cannot undo a completed task’s effects.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/examples/agent-onboarding/sotto.tasks.toml",
      "https://github.com/getsotto/sotto/blob/v0.16.0/examples/agent-onboarding/check_fixture.py",
      "https://github.com/getsotto/sotto/blob/v0.16.0/AGENT-WORKFLOWS.md",
    ],
    closingTitle: "Close the test session",
    closingBody: "After checking refusal, run `sotto lock` and discard the isolated session. A separate data directory alone still shares your OS keyring. Other MCP clients have their own approval settings.",
  },
  {
    slug: "compare-secret-managers",
    topic: "Deployment",
    updated: "2026-12-29",
    navLabel: "Compare",
    tabTitle: "Compare .env Files, SOPS, Sotto and Vault | Sotto",
    description:
      "Compare plaintext .env files, SOPS, Sotto and HashiCorp Vault by storage, access and revocation. Pick a workflow for a trial with disposable credentials.",
    keywords: [
      "sotto vs doppler",
      "sotto vs infisical",
      "sotto vs hashicorp vault",
      "sotto vs sops",
      "secret manager comparison",
      "open-source secret manager alternatives",
    ],
    h1: "Compare .env files, SOPS, Sotto and Vault",
    lead: "Use a blank `.env.example` to describe configuration. Consider SOPS for encrypted files in Git, Sotto for local injection and shared developer environments, or Vault’s database secrets engine when you need credentials issued on demand.",
    quickFacts: [
      {
        label: "Deciding question",
        value: "Do you need to distribute an existing value, store an encrypted file or issue a fresh credential with a lease?",
      },
      {
        label: "What was compared",
        value: "A local Sotto workflow and the documented capabilities of SOPS and Vault. This is a comparison of workflows, with no performance ranking.",
      },
      {
        label: "Trust",
        value: "Sotto is pre-1.0 and has not had a third-party cryptographic audit. Factor that into any production decision.",
      },
    ],
    ctaSecondary: { label: "Open-source secret manager", href: "/open-source-secret-manager" },
    stepsTitle: "Run a fair trial",
    steps: [
      {
        head: "Set one task.",
        body: "Give each candidate the same non-production workload, such as starting an app with two required variables. Record where the plaintext appears and who can change it.",
      },
      {
        head: "Change one value.",
        body: "For Sotto, follow the [dotenv migration](/dotenv-alternative) in a disposable project. Use a reviewed `.env.example` and a trusted test script. Change one value and check which users or processes need a refresh.",
      },
      {
        head: "Withdraw access.",
        body: "Try a fresh read with the old access path, then test any previously copied credential at the issuing service. Record whether you need to rotate that value separately.",
      },
    ],
    terminal: [
      { text: "sotto import .env", kind: "cmd" },
      { text: "sotto check .env.example", kind: "cmd" },
      { text: "sotto run -- ./check-app.sh", kind: "cmd" },
    ],
    comparison: {
      title: "Architectural comparison",
      columns: ["Workflow", "Where access is controlled", "Useful test"],
      rows: [
        ["Plaintext `.env`", "Access to a file and any copies", "Can you find every copy after changing a password?"],
        [
          "[SOPS](https://getsops.io/docs/)",
          "Encrypted files with recipients or key services such as age or a cloud KMS",
          "Can an authorised build decrypt the reviewed file without leaving plaintext in the workspace?",
        ],
        [
          "[Sotto](/open-source-secret-manager)",
          "Local vault keys, environment grants and scoped machine tokens for sync",
          "Can a developer run offline and a [trusted build](/ci-cd-secret-manager) check names without logging values?",
        ],
        [
          "[Vault database secrets engine](https://developer.hashicorp.com/vault/docs/secrets/databases)",
          "Vault policies, database roles and leases for supported databases",
          "Can a workload get a short-lived database login and lose it when its lease ends?",
        ],
      ],
    },
    faqs: [
      {
        q: "Can I use SOPS and Sotto together?",
        a: "Yes, for separate jobs. For example, keep deployment configuration encrypted in Git with SOPS and use Sotto for developer workstations. Assign one source of truth to each secret to avoid conflicting versions.",
      },
      {
        q: "Is a Sotto machine token a dynamic database login?",
        a: "No. The token authorises reads from one Sotto environment. A database password stored there has its own lifecycle. Vault’s database engine can generate database credentials with leases for supported configurations.",
      },
      {
        q: "Should I replace my production secret manager with Sotto today?",
        a: "Keep a working production system in place while you test recovery, audit requirements, rotation and client trust. A [self-hosted deployment](/self-hosted-secret-management) adds operating responsibilities, including restore testing.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/v0.16.0/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/v0.16.0/SECURITY.md",
      "https://getsops.io/docs/",
      "https://developer.hashicorp.com/vault/docs/secrets/databases",
    ],
    closingTitle: "Document the trade-off",
    closingBody: "Record who issues credentials, who can retrieve them, what is logged and how quickly access can be withdrawn. If the main need is local development, start with the [CLI trial](/cli-secret-manager).",
  },
];

export function guideBySlug(slug: string): SeoPageData | undefined {
  return guidePages.find((page) => page.slug === slug);
}
