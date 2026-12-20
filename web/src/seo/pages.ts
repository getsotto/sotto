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
  terminal: SeoTerminalLine[];
  faqs: SeoFaq[];
  citations?: string[];
  closingTitle: string;
  closingBody: string;
}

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
    value: "Apache-2.0; pre-1.0, not yet third-party audited (see [SECURITY.md](https://github.com/getsotto/sotto/blob/main/SECURITY.md))",
  },
];

export const landingFaqs: SeoFaq[] = [
  {
    q: "What is Sotto (getsotto)?",
    a: "Sotto (available at [getsotto.co.uk](https://getsotto.co.uk) and [github.com/getsotto/sotto](https://github.com/getsotto/sotto)) is an [open-source secret manager](/open-source-secret-manager) for developer teams. It encrypts `.env` values, API keys, and credentials on your device with a single Rust crypto core shared between the native CLI and the browser WebAssembly vault.",
  },
  {
    q: "How is Sotto different from keeping plaintext .env files?",
    a: "Plaintext `.env` files end up in Slack, email, screenshots, and stale laptops. Sotto works as a [dotenv alternative](/dotenv-alternative): import your file once with `sotto import .env`, inject secrets into processes in memory via `sotto run`, and sync only encrypted ciphertext across your team.",
  },
  {
    q: "What cryptographic algorithms does Sotto use?",
    a: "Sotto derives a master key locally from your master password (Argon2id) combined with your server-blind secret key, seals an account X25519 keypair, grants per-environment vault keys via X25519 sealed boxes, and encrypts secret names and values with XChaCha20-Poly1305 AEAD bound to associated data (AAD). Native and WebAssembly builds are pinned to identical golden vectors in CI.",
  },
  {
    q: "Can I use Sotto as a CLI secret manager in CI/CD?",
    a: "Yes. The [CLI secret manager](/cli-secret-manager) runs on macOS, Linux, and Windows, and [CI/CD secrets](/ci-cd-secret-manager) use scoped, expiring machine tokens (`SOTTO_TOKEN`) with the official GitHub Action or any CI runner.",
  },
  {
    q: "Can AI coding agents run tasks with Sotto secrets?",
    a: "Yes. With [AI agent secrets (MCP)](/ai-agent-secrets), you declare fixed commands in `sotto.tasks.toml`, approve each task and environment interactively on your machine, and expose `sotto mcp` over stdio. The agent can discover task names and request an approved run without receiving raw secret values or choosing arbitrary commands.",
  },
  {
    q: "Can I self-host Sotto on my own infrastructure?",
    a: "Yes. Sotto is Apache-2.0 and ships with a single Docker Compose stack for [self-hosted secret management](/self-hosted-secret-management) with no plan limits. You can also run completely locally without any server.",
  },
  {
    q: "How does Sotto compare to .env files, SOPS, or hosted secret managers?",
    a: "Sotto encrypts locally like a client-side tool while still providing versioned team sync, environment diffing, key rotation on member removal, CI machine tokens, and burn-after-reading links. See the full [secret manager comparison](/compare-secret-managers) for architectural trade-offs and when another tool is a better fit.",
  },
];

export const guidePages: SeoPageData[] = [
  {
    slug: "share-secrets-securely",
    navLabel: "Share secrets",
    tabTitle: "Share Secrets Securely with Encryption | Sotto",
    description:
      "Send passwords, API keys, and tokens without pasting them into chat. Sotto encrypts secrets locally and shares them through a burn-after-reading link.",
    keywords: [
      "share secrets securely",
      "encrypted secret sharing",
      "developer secret manager",
      "sotto",
      "getsotto",
    ],
    h1: "Share secrets securely.",
    lead: "Send passwords, tokens, and keys without pasting them into chat, tickets, or email. Sotto encrypts each secret on your machine. Anyone with the complete link can use it while it is active. An optional passphrase adds another factor.",
    ctaSecondary: { label: "Try a one-time link", href: "/one-time-secret-links" },
    stepsTitle: "How sharing works",
    steps: [
      {
        head: "Encrypt on your machine.",
        body: "The secret never leaves your device in readable form.",
      },
      {
        head: "Send a link, not the secret.",
        body: "One command produces a share link you can paste anywhere.",
      },
      {
        head: "It burns after reading.",
        body: "The link works once, then stops working. All that is left in chat is a dead link.",
      },
    ],
    terminal: [
      { text: "sotto share STRIPE_SECRET_KEY", kind: "cmd" },
      { text: "share link (acme-api/dev) - burns after 1 view(s):", kind: "dim" },
      {
        text: "https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        kind: "value",
      },
    ],
    faqs: [
      {
        q: "Can Sotto read the secrets I share?",
        a: "No. Encryption happens on your machine before anything is uploaded. The server stores ciphertext it cannot read.",
      },
      {
        q: "Does the recipient need a Sotto account?",
        a: "No. They open the link in a browser and read the secret once. No account, no install.",
      },
      {
        q: "What happens once it has been read?",
        a: "The link burns. Anyone who tries it afterwards gets a message that it is no longer valid. The server retains the encrypted blob, which it cannot decrypt.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/main/SECURITY.md",
    ],
    closingTitle: "Stop pasting secrets into chat",
    closingBody:
      "Use Sotto as your [open-source secret manager](/open-source-secret-manager) or send a free one-time link to share your first secret. No account is needed by the recipient.",
  },
  {
    slug: "share-env-files",
    navLabel: "Share .env files",
    tabTitle: "Share .env Files Securely with Your Team | Sotto",
    description:
      "Your .env holds every key your app needs. Import and share .env files with your team using Sotto, an end-to-end encrypted secret manager.",
    keywords: [
      "share env files",
      "share .env securely",
      "sync .env files",
      "env secret manager",
      "sotto",
    ],
    h1: "Share .env files without the screenshot dance.",
    lead: "Your `.env` holds every key your app needs, and today it travels by screenshot, Slack paste, or shoulder surf. Import it into Sotto and share it with your team encrypted end to end.",
    ctaSecondary: { label: "Explore the dotenv alternative", href: "/dotenv-alternative" },
    stepsTitle: "From file to shared vault",
    steps: [
      {
        head: "Import what you have.",
        body: "`sotto import .env` encrypts every value locally. The file itself never leaves your machine.",
      },
      {
        head: "Grant your team.",
        body: "Teammates get access through cryptography, not a permission bit. They decrypt on their own machines.",
      },
      {
        head: "Stay in sync.",
        body: "Change a value in one place, push, and teammates get it on their next pull. Remove someone and the keys rotate away from them.",
      },
    ],
    terminal: [
      { text: "sotto import .env", kind: "cmd" },
      { text: "imported 14 secret(s) into acme-api (dev)", kind: "dim" },
      { text: "sotto push", kind: "cmd" },
      { text: "pushed acme-api/dev - revision 1", kind: "dim" },
    ],
    faqs: [
      {
        q: "Do I have to delete my .env file?",
        a: "No. Sotto reads it and encrypts the values into your vault. Keep the file, gitignore it, or delete it - your call.",
      },
      {
        q: "How do teammates get updates?",
        a: "They pull. Changed values sync as ciphertext and decrypt on their machines with their own grant.",
      },
      {
        q: "What if someone leaves the team?",
        a: "Remove them and Sotto rotates the affected keys, so their old grants decrypt nothing going forward.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/README.md"],
    closingTitle: "One vault, whole team",
    closingBody:
      "Sotto is an open-source secret manager that can be [self-hosted](/self-hosted-secret-management). Import your `.env` in under a minute.",
  },
  {
    slug: "one-time-secret-links",
    navLabel: "One-time links",
    tabTitle: "One-Time Secret Links That Burn After Reading | Sotto",
    description:
      "Create an encrypted one-time secret link that burns after reading. Share credentials safely with optional passphrase protection and no recipient account.",
    keywords: [
      "one-time secret links",
      "burn after reading secret",
      "encrypted secret link",
      "onetimesecret alternative",
      "sotto",
    ],
    h1: "One-time links that burn after reading.",
    lead: "Create a link that reveals a secret exactly once, then stops working. The complete link is a bearer credential, so anyone who obtains it can use a remaining view unless you also require a passphrase.",
    ctaSecondary: { label: "How sharing works", href: "/share-secrets-securely" },
    stepsTitle: "Send once, read once",
    steps: [
      {
        head: "Create the link.",
        body: "From the command line or the web vault, in seconds. Need more than one view, or an expiry? `--views` and `--expire` have you covered.",
      },
      {
        head: "Send it anywhere.",
        body: "Email, chat, ticket. Anyone who obtains the complete link can use a remaining view. Add a passphrase when the link alone should not grant access.",
      },
      {
        head: "First view burns it.",
        body: "Once it is read, the server refuses every later request for it, so a forwarded link reveals nothing. The server retains the encrypted blob after the link is used, but never has the key.",
      },
    ],
    terminal: [
      { text: "sotto share WIFI_PASSWORD --views 1", kind: "cmd" },
      { text: "share link (acme-api/dev) - burns after 1 view(s):", kind: "dim" },
      {
        text: "https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        kind: "value",
      },
    ],
    faqs: [
      {
        q: "Does the recipient need an account?",
        a: "No. They open the link, read the secret, and the link burns. Nothing to install or sign up for.",
      },
      {
        q: "Can the secret be read twice?",
        a: "No. The first read burns the link, unless you explicitly allowed more with `--views`. After that it only says the link is no longer valid.",
      },
      {
        q: "How is this different from emailing the secret?",
        a: "Email keeps a readable copy forever, in your sent folder and theirs. A burn-after-reading link stops working once it is read. The server retains only ciphertext it cannot decrypt.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/SECURITY.md"],
    closingTitle: "Send your first burning link",
    closingBody:
      "The recipient opens a free one-time link without creating an account. Need ongoing team access? Use Sotto as your [CLI secret manager](/cli-secret-manager).",
  },
  {
    slug: "share-api-keys-securely",
    navLabel: "Share API keys",
    tabTitle: "Share API Keys Securely with Your Team | Sotto",
    description:
      "API keys unlock billing, email, and infrastructure. Store, share, and rotate API keys across your team and CI/CD with Sotto's encrypted secret manager.",
    keywords: [
      "share api keys securely",
      "api key manager",
      "rotate api keys",
      "developer secret manager",
      "sotto",
    ],
    h1: "Share API keys without pasting them into chat.",
    lead: "An API key in chat is a leak with extra steps. Store keys in Sotto, share them with the teammates who need them, and rotate them in one place when they leak.",
    ctaSecondary: { label: "CI/CD secrets", href: "/ci-cd-secret-manager" },
    stepsTitle: "Keys in, leaks out",
    steps: [
      {
        head: "Store the key once.",
        body: "`sotto set` takes the value through a hidden prompt, so it never lands in your shell history.",
      },
      {
        head: "Share it two ways.",
        body: "Grant an environment to a teammate for ongoing access, or send a one-time link for a single handover.",
      },
      {
        head: "Rotate in one place.",
        body: "Revoke the old key at the provider, set the new one, and push. Teammates get it on their next pull, and CI on its next run.",
      },
    ],
    terminal: [
      { text: "sotto set STRIPE_SECRET_KEY", kind: "cmd" },
      { text: "Value:", kind: "dim" },
      { text: "set STRIPE_SECRET_KEY (acme-api/dev)", kind: "dim" },
      { text: "sotto share STRIPE_SECRET_KEY", kind: "cmd" },
      { text: "share link (acme-api/dev) - burns after 1 view(s):", kind: "dim" },
      {
        text: "https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        kind: "value",
      },
    ],
    faqs: [
      {
        q: "What is the difference between a grant and a link?",
        a: "A grant gives a teammate ongoing access to an environment. A link hands one secret to one reader, once, then burns.",
      },
      {
        q: "How does CI get secrets?",
        a: "Hand CI a scoped machine token (`SOTTO_TOKEN`) instead of the key itself. Revoke the token and CI loses access without touching the key.",
      },
      {
        q: "Someone pasted a key in chat. Now what?",
        a: "Rotate it: revoke the old key at the provider, set the new value, and push. Teammates get it on their next pull. Then delete the message.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/README.md"],
    closingTitle: "Keys change. Chat is forever.",
    closingBody:
      "Run Sotto locally or self-host it, and share a free one-time link with anyone or set up [CI/CD secrets](/ci-cd-secret-manager).",
  },
  {
    slug: "send-password-securely",
    navLabel: "Send passwords",
    tabTitle: "Send a Password Securely with a One-Time Link | Sotto",
    description:
      "Send a password through a link that stops working after one read, without putting the password in chat or email. Encrypted locally, no recipient account.",
    keywords: [
      "send password securely",
      "share password safely",
      "one-time password link",
      "encrypted password sharing",
      "sotto",
    ],
    h1: "Send a password that can only be read once.",
    lead: "Some secrets need a short-lived handover: a wifi password, a door code, a temporary login. Sotto wraps them in a link that stops working after its allowed views, without putting the password in chat or email.",
    ctaSecondary: { label: "Try a one-time link", href: "/one-time-secret-links" },
    stepsTitle: "One secret, one view",
    steps: [
      {
        head: "Create the link.",
        body: "One command, from a secret you already store or one you type on the spot.",
      },
      {
        head: "Send it anywhere.",
        body: "Text, email, chat. The channel sees only the complete link, which grants access while active unless you require a passphrase.",
      },
      {
        head: "First view burns it.",
        body: "The moment it is read, the link stops working. Screenshots of it are useless afterwards.",
      },
    ],
    terminal: [
      { text: "sotto share WIFI_PASSWORD", kind: "cmd" },
      { text: "share link (acme-api/dev) - burns after 1 view(s):", kind: "dim" },
      {
        text: "https://getsotto.co.uk/s/00112233445566778899aabbccddeeff#AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8",
        kind: "value",
      },
    ],
    faqs: [
      {
        q: "Does my mum need to install anything?",
        a: "No. She opens the link, reads the password, and the link burns. A browser is the whole requirement.",
      },
      {
        q: "What if she opens it again later?",
        a: "She gets a message that the link is no longer valid. If she needs the password again, send a fresh link.",
      },
      {
        q: "Can I add a passphrase on top?",
        a: "Yes. `sotto share WIFI_PASSWORD --passphrase` prompts for one, so reading the link needs the link and the phrase.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/SECURITY.md"],
    closingTitle: "Stop texting passwords in plain text",
    closingBody:
      "Create a free one-time link in under a minute; the recipient needs no account. Learn more about [sharing secrets securely](/share-secrets-securely).",
  },
  {
    slug: "self-hosted-secret-management",
    navLabel: "Self-hosting",
    tabTitle: "Self-Hosted Secret Manager with Docker Compose | Sotto",
    description:
      "Run your own self-hosted secret manager with one Docker Compose stack. Apache-2.0, zero-knowledge ciphertext only, no plan limits on your own server.",
    keywords: [
      "self-hosted secret manager",
      "self-hosted secret management",
      "docker secret manager",
      "open-source secret server",
      "sotto",
    ],
    h1: "Secret management you can self-host.",
    lead: "Sotto is an Apache-2.0 secret manager that ships as one Docker Compose stack: the sync server, Postgres, and Caddy for HTTPS. Your devices hold the keys; the box only ever sees ciphertext.",
    quickFacts: [
      { label: "Stack", value: "Rust sync server (`sotto-server`), PostgreSQL, and Caddy with automatic HTTPS" },
      { label: "Licence and limits", value: "Apache-2.0 with no plan limits, seat caps, or hosted-service checks" },
      { label: "Telemetry", value: "One anonymous version ping per day by default; disable with `SOTTO_TELEMETRY=off` or `DO_NOT_TRACK=1`" },
      { label: "Optional Access", value: "Supports optional Sotto Access OIDC integration for self-hosted organisation workflows" },
    ],
    ctaSecondary: { label: "Open-source secret manager", href: "/open-source-secret-manager" },
    stepsTitle: "Your box in three moves",
    steps: [
      {
        head: "Start the box.",
        body: "Point DNS at a machine, fill in a handful of variables, and bring the stack up. The [deployment runbook](https://github.com/getsotto/sotto/blob/main/deploy/README.md) walks through each one.",
      },
      {
        head: "Log in against your own server.",
        body: "Point the CLI and the web vault at your origin. Same app, same flow, your infrastructure.",
      },
      {
        head: "Keep it yours.",
        body: "Backups run from one script, and the anonymous version ping switches off with `SOTTO_TELEMETRY=off`.",
      },
    ],
    terminal: [
      { text: "curl https://secrets.example.com/health", kind: "cmd" },
      { text: "ok", kind: "dim" },
    ],
    faqs: [
      {
        q: "What leaves my box?",
        a: "By default, one anonymous version ping a day. Set `SOTTO_TELEMETRY=off` to stop even that.",
      },
      {
        q: "What do I need?",
        a: "A box with Docker, a domain with DNS pointed at it, and a GitHub OAuth app for logins. The deploy runbook covers all three.",
      },
      {
        q: "Who can read my secrets?",
        a: "Only devices holding a grant. The server enforces the grant graph but stores ciphertext it cannot decrypt.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/main/deploy/README.md",
      "https://github.com/getsotto/sotto/blob/main/SECURITY.md",
    ],
    closingTitle: "Your box, your ciphertext",
    closingBody:
      "Apache-2.0 and self-hostable with no plan limits or hosted-service checks. Follow the [deployment runbook](https://github.com/getsotto/sotto/blob/main/deploy/README.md) to run your own server.",
  },
  {
    slug: "open-source-secret-manager",
    navLabel: "Open-source secret manager",
    tabTitle: "Open-Source Zero-Knowledge Secret Manager | Sotto",
    description:
      "Sotto (getsotto) is an Apache-2.0, zero-knowledge secret manager built in Rust. Encrypt secrets locally, sync ciphertext, and inspect every line of code.",
    keywords: [
      "open source secret manager",
      "open-source secret manager",
      "zero-knowledge secret manager",
      "encrypted secret manager",
      "sotto secret manager",
      "getsotto",
    ],
    h1: "An open-source secret manager with zero-knowledge crypto.",
    lead: "Sotto (`getsotto`) is an Apache-2.0 secret manager built around one Rust cryptographic core shared by the native CLI and the browser WebAssembly vault. Plaintext never leaves your devices, whether you run locally, self-host, or sync through Sotto Cloud.",
    quickFacts: [
      { label: "Key hierarchy", value: "Argon2id + server-blind secret key -> X25519 account keypair -> per-environment vault key -> per-secret data key" },
      { label: "Cipher", value: "XChaCha20-Poly1305 AEAD bound to associated data (AAD) so ciphertext substitution and rollback fail closed" },
      { label: "Verification", value: "Native-to-WASM golden vectors in CI, `cargo-fuzz` codec targets, Kani parser proofs, and keyless Sigstore release signatures" },
      { label: "Audit status", value: "Pre-1.0 and not yet third-party audited; recommended for development and staging secrets until audited" },
    ],
    ctaSecondary: { label: "Compare secret managers", href: "/compare-secret-managers" },
    stepsTitle: "Verifiable security, three ways to run",
    steps: [
      {
        head: "One Rust crypto core everywhere.",
        body: "Argon2id key derivation, XChaCha20-Poly1305 AEAD, and X25519 sealed-box team grants compile to native binaries and WebAssembly, verified by byte-for-byte golden vectors in CI.",
      },
      {
        head: "Local-first, self-hosted, or Cloud.",
        body: "Start offline with an encrypted vault on your machine, bring up your own [self-hosted server](/self-hosted-secret-management) with Docker Compose, or sync via `getsotto.co.uk`.",
      },
      {
        head: "Transparent and Apache-2.0 licensed.",
        body: "Read the [threat model](https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md), verify Sigstore-signed releases, and inspect every line of the CLI, server, and web client on GitHub.",
      },
    ],
    terminal: [
      { text: "sotto init", kind: "cmd" },
      { text: "initialised `acme-api` (dev)", kind: "dim" },
      { text: "sotto set DATABASE_URL", kind: "cmd" },
      { text: "Value:", kind: "dim" },
      { text: "set DATABASE_URL (acme-api/dev)", kind: "dim" },
      { text: "sotto run -- npm start", kind: "cmd" },
      { text: "ready on http://localhost:3000", kind: "value" },
    ],
    faqs: [
      {
        q: "Has Sotto had a third-party cryptographic audit?",
        a: "Not yet. Sotto is pre-1.0 and publishes its threat model, Kani proofs, fuzz targets, and golden vectors openly. Use it for development and staging secrets until an independent audit is complete.",
      },
      {
        q: "What metadata can the server still see?",
        a: "Zero-knowledge covers secret names and values, not all metadata. An operator or database thief can still observe your email and OAuth identity, the sharing and grant graph, approximate secret sizes, timestamps, and per-environment revisions.",
      },
      {
        q: "How does team access work in a zero-knowledge secret manager?",
        a: "Each environment has its own encryption key. Granting access seals that key to a teammate's X25519 public key, and removing a member rotates the environment key so past grants stop working.",
      },
      {
        q: "Is Sotto free to use?",
        a: "Yes. Local usage and self-hosting are free under the Apache-2.0 licence with no plan limits. Optional hosted sync is available through Sotto Cloud.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/main/SECURITY.md",
    ],
    closingTitle: "Inspect the code, keep the keys",
    closingBody:
      "Install Sotto on macOS, Linux, or Windows, or read the source at [github.com/getsotto/sotto](https://github.com/getsotto/sotto).",
  },
  {
    slug: "cli-secret-manager",
    navLabel: "CLI secret manager",
    tabTitle: "CLI Secret Manager for Developers | Sotto",
    description:
      "Manage encrypted secrets from your terminal with Sotto. Inject env vars with sotto run, diff environments, and work offline on macOS, Linux, and Windows.",
    keywords: [
      "cli secret manager",
      "command line secret manager",
      "terminal secret manager",
      "developer secret manager",
      "sotto cli",
    ],
    h1: "A CLI secret manager built for your terminal.",
    lead: "Store secrets in an encrypted local vault, switch between `dev`, `staging`, and `prod`, and inject variables into any command with `sotto run`. No plaintext files on disk, no shell history leaks, and full offline support.",
    quickFacts: [
      { label: "Binaries", value: "Signed native binaries for macOS (Apple Silicon and Intel), Linux (x86_64 and ARM64), and Windows x86_64" },
      { label: "Offline mode", value: "Encrypted local SQLite vault with OS keychain unlock; no account or server required" },
      { label: "Environments", value: "`dev`, `staging`, and `prod` with `sotto env ls`, `use`, `diff`, and `copy`" },
      { label: "Ergonomics", value: "Built-in terminal dashboard, clipboard auto-clear (`sotto get -c`), and bash/zsh/fish completions" },
    ],
    ctaSecondary: { label: "Dotenv alternative", href: "/dotenv-alternative" },
    stepsTitle: "From install to running your app",
    steps: [
      {
        head: "Store secrets without shell history leaks.",
        body: "`sotto set` reads values from a hidden prompt or stdin and encrypts them before they touch disk. `sotto get -c` copies a value and clears the clipboard after 45 seconds.",
      },
      {
        head: "Inject secrets into any process.",
        body: "`sotto run -- npm start` passes the active environment's secrets directly to the child process. Your parent shell stays clean and nothing is written to a `.env` file.",
      },
      {
        head: "Manage multiple environments cleanly.",
        body: "Use `sotto env use`, `sotto env diff`, and `sotto env copy` to compare and promote configuration across `dev`, `staging`, and `prod`.",
      },
    ],
    terminal: [
      { text: "sotto env use staging", kind: "cmd" },
      { text: "active environment: staging", kind: "dim" },
      { text: "sotto env diff dev staging", kind: "cmd" },
      { text: "! DATABASE_URL", kind: "dim" },
      { text: "< DEBUG_MODE", kind: "dim" },
      { text: "sotto run -- npm start", kind: "cmd" },
      { text: "ready on http://localhost:3000", kind: "value" },
    ],
    faqs: [
      {
        q: "Which operating systems does the Sotto CLI support?",
        a: "Prebuilt, Sigstore-signed binaries ship for macOS (Apple Silicon and Intel), Linux (x86_64 and ARM64), and Windows x86_64, plus a Homebrew preview tap on macOS.",
      },
      {
        q: "Does the CLI work offline without an account?",
        a: "Yes. Every local command (`init`, `set`, `get`, `ls`, `import`, `export`, `run`, `env`) works completely offline with no account and no server.",
      },
      {
        q: "Does Sotto support shell completions and an interactive view?",
        a: "Yes. Run `sotto completions bash`, `zsh`, or `fish` for tab completion, or launch the built-in terminal dashboard to browse environments and history.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/README.md"],
    closingTitle: "Keep secrets out of your shell history",
    closingBody:
      "Install the Sotto CLI in one command and pair it with [CI/CD secrets](/ci-cd-secret-manager) or [AI agent tasks](/ai-agent-secrets).",
  },
  {
    slug: "dotenv-alternative",
    navLabel: "Dotenv alternative",
    tabTitle: "Encrypted Dotenv Alternative for .env Files | Sotto",
    description:
      "Replace scattered plaintext .env files with Sotto. Import existing dotenv files into an encrypted vault, inject secrets in memory, and sync teams safely.",
    keywords: [
      "dotenv alternative",
      "env file manager",
      "encrypted .env",
      "environment variable manager",
      "manage .env files",
      "sotto",
    ],
    h1: "An encrypted dotenv alternative that stays out of your way.",
    lead: "Plaintext `.env` files drift out of date, leak into screenshots, and accidentally get committed. Sotto imports your existing `.env` in one command, encrypts every value locally, and injects them only when your app runs.",
    quickFacts: [
      { label: "Migration", value: "One command (`sotto import .env`) encrypts all keys locally without changing app code" },
      { label: "Runtime", value: "`sotto run -- <cmd>` injects secrets into child process memory; standard `process.env` / `os.environ` keeps working" },
      { label: "Git safety", value: "Commit `sotto.toml` safely; it stores only project metadata and never secret values" },
      { label: "Export formats", value: "`sotto export --format dotenv|shell|json --reveal` when a downstream tool needs a file" },
    ],
    ctaSecondary: { label: "Share .env files", href: "/share-env-files" },
    stepsTitle: "Leave plaintext .env files behind",
    steps: [
      {
        head: "Import your existing .env file.",
        body: "Run `sotto import .env` to pull every key into your encrypted project vault. Commit `sotto.toml` safely; it stores only project metadata, never secret values.",
      },
      {
        head: "Run apps without writing plaintext to disk.",
        body: "Prefix your dev or test command with `sotto run --` so secrets exist only in the child process environment. Export back to dotenv, shell, or JSON whenever a tool requires a file.",
      },
      {
        head: "Diff and sync across environments.",
        body: "Compare `dev`, `staging`, and `prod` with `sotto env diff` without printing secret values, and sync updates across your team as ciphertext.",
      },
    ],
    terminal: [
      { text: "sotto import .env", kind: "cmd" },
      { text: "imported 14 secret(s) into acme-api (dev)", kind: "dim" },
      { text: "sotto run -- npm start", kind: "cmd" },
      { text: "ready on http://localhost:3000", kind: "value" },
    ],
    faqs: [
      {
        q: "Do I have to change my application code to stop using .env?",
        a: "No. Your app still reads standard environment variables (`process.env`, `os.environ`, `std::env`). `sotto run -- <cmd>` injects them before the process starts.",
      },
      {
        q: "Can I still export a .env file if another tool expects one?",
        a: "Yes. `sotto export --format dotenv --reveal` prints dotenv syntax, and `--format` also supports `shell` and `json`. On a terminal it refuses to print plaintext unless you pass `--reveal`.",
      },
      {
        q: "Is sotto.toml safe to commit to Git?",
        a: "Yes. `sotto.toml` contains only the project id, project name, default environment, and optional organisation id. It holds no secret values and grants no access on its own.",
      },
    ],
    citations: ["https://github.com/getsotto/sotto/blob/main/README.md"],
    closingTitle: "Stop chasing out-of-date .env files",
    closingBody:
      "Import your project's `.env` into Sotto in under a minute, or see how to [share .env files with your team](/share-env-files).",
  },
  {
    slug: "ci-cd-secret-manager",
    navLabel: "CI/CD secrets",
    tabTitle: "CI/CD Secret Manager & GitHub Actions | Sotto",
    description:
      "Inject encrypted secrets into GitHub Actions and CI/CD pipelines with Sotto. Use scoped, expiring machine tokens (SOTTO_TOKEN) and revoke access in one command.",
    keywords: [
      "ci/cd secret manager",
      "github actions secret manager",
      "inject secrets in ci",
      "machine tokens",
      "devops secret manager",
      "sotto",
    ],
    h1: "Inject encrypted secrets into CI/CD pipelines.",
    lead: "Stop copying every API key into every CI provider by hand. Issue a scoped, expiring machine token for one environment, pass `SOTTO_TOKEN` to your pipeline, and let `sotto run` decrypt secrets directly inside the runner.",
    quickFacts: [
      { label: "Token scope", value: "One environment per machine token, 1-365 day expiry (server default 90 days)" },
      { label: "Zero-knowledge fetch", value: "Token format `<smt_api-token>.<MT1-...>`; the server sees only the hashed API prefix, never the decryption key" },
      { label: "GitHub Action", value: "`getsotto/sotto-action` verifies SHA-256 checksums and Sigstore bundles before running" },
      { label: "Performance", value: "Single compressed snapshot fetch with `rustls` on Linux to avoid OpenSSL cert-bundle startup overhead" },
    ],
    ctaSecondary: { label: "CLI secret manager", href: "/cli-secret-manager" },
    stepsTitle: "One scoped token per pipeline",
    steps: [
      {
        head: "Issue an expiring machine token.",
        body: "`sotto token create` wraps a single environment's key for CI with an expiry date and accountable issuer in the organisation audit log.",
      },
      {
        head: "Install Sotto in GitHub Actions or any runner.",
        body: "Use `getsotto/sotto-action` to install a pinned, checksum- and Sigstore-verified release, and set `SOTTO_SERVER` and `SOTTO_TOKEN`.",
      },
      {
        head: "Revoke and rotate without touching every key.",
        body: "Run `sotto token revoke` and `sotto rotate` to cut off a compromised pipeline token immediately without re-copying secrets across repositories.",
      },
    ],
    terminal: [
      { text: "sotto token create --name github-ci --expires-in-days 90", kind: "cmd" },
      {
        text: "machine token `github-ci` for acme-api/staging, expires 2027-02-22T00:00:00Z - save it now; it is never shown again:",
        kind: "dim",
      },
      { text: "smt_0011223344556677.MT1-XXXX-XXXX-XXXX", kind: "value" },
      { text: "SOTTO_SERVER=https://getsotto.co.uk SOTTO_TOKEN=... sotto run -- npm test", kind: "cmd" },
      { text: "ok", kind: "dim" },
    ],
    faqs: [
      {
        q: "Why does Sotto require SOTTO_SERVER in CI?",
        a: "When `SOTTO_TOKEN` is set, `sotto run` and `sotto export` never fall back to a default server. That guarantees a machine token is only sent to the exact server URL you configured.",
      },
      {
        q: "Can a machine token read other environments or projects?",
        a: "No. Each machine token is scoped to a single environment and can be given an expiry date and revoked independently.",
      },
      {
        q: "Does this work with a self-hosted Sotto server?",
        a: "Yes. Set `SOTTO_SERVER` to your self-hosted origin. The Setup action only verifies and installs the binary, so the later `sotto run` or `sotto export` command fetches and decrypts ciphertext from your own server.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto-action",
      "https://github.com/getsotto/sotto/blob/main/README.md",
    ],
    closingTitle: "Keep CI pipelines in sync automatically",
    closingBody:
      "Update a secret once in Sotto and every authorised pipeline picks it up on the next run. Works with Sotto Cloud or a [self-hosted secret manager](/self-hosted-secret-management).",
  },
  {
    slug: "ai-agent-secrets",
    navLabel: "AI agent secrets",
    tabTitle: "MCP Secret Manager for AI Coding Agents | Sotto",
    description:
      "Let local AI coding agents run approved test and build tasks with secrets over MCP without handing them plaintext .env files or arbitrary commands.",
    keywords: [
      "ai agent secrets",
      "mcp secret manager",
      "coding agent env secrets",
      "sotto mcp",
      "model context protocol secrets",
      "claude code cursor secrets",
    ],
    h1: "Let AI coding agents run tasks without reading your secrets.",
    lead: "Local coding agents often need to run integration tests or build scripts that depend on API keys, but handing an agent a plaintext `.env` file puts your credentials into model context and logs. Sotto exposes project-declared tasks over a local MCP server (`sotto mcp`) with explicit human approval.",
    quickFacts: [
      { label: "Protocol", value: "Local Model Context Protocol (MCP) server over stdio (`sotto mcp`)" },
      { label: "Task manifest", value: "Checked-in `sotto.tasks.toml` declaring fixed task names, executables, arguments, environments, and timeouts" },
      { label: "Approval binding", value: "Interactive local approval stored outside the repo, fingerprinted to project, declaration, resolved executable, and environment" },
      { label: "Honest boundary", value: "The agent cannot supply commands, arguments, or read secret values; however, Sotto does not sandbox the approved project code itself" },
    ],
    ctaSecondary: { label: "CLI secret manager", href: "/cli-secret-manager" },
    stepsTitle: "Approval-gated tasks over MCP",
    steps: [
      {
        head: "Declare fixed tasks in sotto.tasks.toml.",
        body: "Commit a reviewed `sotto.tasks.toml` naming the exact executable, argument array, allowed environments, and timeout. No secret values live in the manifest; verify it with `sotto task validate`.",
      },
      {
        head: "Approve each task interactively.",
        body: "Run `sotto task approve test --env dev` to review the resolved executable, arguments, and trust warning. Editing the manifest or changing the resolved binary invalidates the approval automatically.",
      },
      {
        head: "Connect your local MCP host.",
        body: "Configure your coding agent to launch `sotto mcp` in the project directory over stdio, then unlock Sotto in your own terminal. The agent discovers declared task names and requests approved runs while Sotto discards raw child stdout and stderr.",
      },
    ],
    terminal: [
      { text: "sotto task validate", kind: "cmd" },
      { text: "valid: 1 task", kind: "dim" },
      { text: "sotto task approve test --env dev", kind: "cmd" },
      { text: 'approved task "test" for environment "dev"', kind: "dim" },
      { text: "sotto task run test --env dev", kind: "cmd" },
      { text: 'task "test" completed successfully in environment "dev"', kind: "value" },
    ],
    faqs: [
      {
        q: "Can an AI coding agent read my secret values through sotto mcp?",
        a: "No. The MCP interface only lets an agent discover declared task names and request a pre-approved task run. It cannot ask for secret values, pick arbitrary commands, or override arguments, and Sotto discards raw task stdout and stderr.",
      },
      {
        q: "Does Sotto sandbox the code executed by an approved task?",
        a: "No. An approved task runs your current project code with plaintext secrets from the selected environment, so that code can still disclose secrets through files or network calls. Only approve project code and dependencies you trust.",
      },
      {
        q: "What happens if a task declaration or executable changes?",
        a: "Approvals are fingerprinted to the project ID, canonical root, task declaration, resolved executable path, and environment. Any execution-relevant change invalidates the old approval until you review and approve it again.",
      },
      {
        q: "How do I audit or revoke approved agent tasks?",
        a: "Run `sotto task approvals` (or `sotto task approvals --json`) to inspect stored local approvals and `sotto task revoke <name> --env <env>` to revoke one immediately.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/main/AGENT-WORKFLOWS.md",
      "https://github.com/getsotto/sotto/blob/main/SECURITY.md",
    ],
    closingTitle: "Keep secrets out of LLM context windows",
    closingBody:
      "Read the complete [agent task workflow guide](https://github.com/getsotto/sotto/blob/main/AGENT-WORKFLOWS.md) or pair `sotto mcp` with Sotto as your [dotenv alternative](/dotenv-alternative).",
  },
  {
    slug: "compare-secret-managers",
    navLabel: "Compare",
    tabTitle: "Sotto vs .env, SOPS, and Hosted Secret Managers | Sotto",
    description:
      "An architectural comparison of Sotto (getsotto) against plaintext .env files, Git-encrypted files like SOPS, and server-side vaults, including honest trade-offs.",
    keywords: [
      "sotto vs doppler",
      "sotto vs infisical",
      "sotto vs hashicorp vault",
      "sotto vs sops",
      "secret manager comparison",
      "open-source secret manager alternatives",
    ],
    h1: "How Sotto compares to other ways teams manage secrets.",
    lead: "Choosing a secret manager is an architectural trade-off between zero-knowledge cryptography, local ergonomics, operational weight, and compliance maturity. Here is how Sotto (`getsotto`) compares across the main approaches, including where another tool is the better choice today.",
    quickFacts: [
      { label: "Best fit for Sotto", value: "Developer teams wanting local-first encrypted `.env` workflows, zero-knowledge sync, CI machine tokens, MCP agent tasks, and simple Apache-2.0 self-hosting" },
      { label: "When to choose an enterprise vault", value: "Critical production secrets requiring a third-party cryptographic audit, HSM auto-unseal, or dynamic short-lived database credentials today" },
      { label: "Core difference", value: "One Rust crypto core shared across native CLI and browser WebAssembly; server never receives plaintext or usable keys" },
    ],
    ctaSecondary: { label: "Open-source secret manager", href: "/open-source-secret-manager" },
    stepsTitle: "Choosing the right tool for your threat model",
    steps: [
      {
        head: "Decide where decryption is allowed to happen.",
        body: "Server-side vaults can decrypt secrets centrally for dynamic leases and integrations, which makes the server a high-value target. Sotto decrypts only on authorised client devices and CI runners so a database dump yields only ciphertext.",
      },
      {
        head: "Decide how much infrastructure you want to run.",
        body: "Sotto starts offline with zero server setup and scales to a single Docker Compose file with Postgres and Caddy when a team wants sync, audit logs, and one-time links.",
      },
      {
        head: "Match maturity to your risk bar.",
        body: "Sotto is pre-1.0 and has not yet completed a third-party cryptographic audit. Use it for development, staging, and homelab secrets today; keep regulated production crown jewels in an audited system until the audit ships.",
      },
    ],
    comparison: {
      title: "Architectural comparison",
      intro: "A factual breakdown of the four common secret-management models.",
      columns: ["Dimension", "Plaintext .env", "Git-encrypted (e.g. SOPS)", "Server-side / enterprise vaults", "Sotto (getsotto)"],
      rows: [
        ["Server sees plaintext", "N/A (leaks via chat/git)", "No (encrypted in Git)", "Typically yes (server or KMS decrypts)", "No (client-side E2EE ciphertext only)"],
        ["Offline local workflow", "Yes (unencrypted on disk)", "Requires local KMS/key access", "Usually requires network access", "Yes (encrypted local SQLite vault)"],
        ["Team onboarding and revocation", "Manual copy/paste; no rotation", "Re-encrypt and commit via PR", "Central ACLs and server revocation", "X25519 grants; key rotation on removal"],
        ["One-time share links", "No", "No", "Varies by product", "Built-in burn-after-reading links"],
        ["AI coding agent tasks (MCP)", "Raw file exposed to agent", "Manual wrapper scripts", "Varies by product", "Built-in approval-gated `sotto mcp`"],
        ["Self-hosting footprint", "None", "Git repository + KMS/age keys", "Multi-service cluster or enterprise stack", "One Docker Compose stack (Apache-2.0, no limits)"],
        ["Third-party crypto audit", "N/A", "Mature ecosystem", "Audited enterprise options exist", "Pre-1.0, not yet third-party audited"],
      ],
    },
    terminal: [
      { text: "sotto import .env", kind: "cmd" },
      { text: "imported 14 secret(s) into acme-api (dev)", kind: "dim" },
      { text: "sotto env diff dev staging", kind: "cmd" },
      { text: "! DATABASE_URL", kind: "dim" },
      { text: "sotto run -- npm start", kind: "cmd" },
      { text: "ready on http://localhost:3000", kind: "value" },
    ],
    faqs: [
      {
        q: "How is Sotto different from SOPS or git-crypt?",
        a: "SOPS and git-crypt store encrypted files in Git and tie key management to GPG, age, or cloud KMS, requiring commits and pull requests to rotate or re-encrypt secrets. Sotto keeps secrets out of Git altogether, manages environments and history in an encrypted vault, rotates keys on member removal, and adds CI machine tokens, a WebAssembly browser vault, and burn-after-reading links.",
      },
      {
        q: "How is Sotto different from HashiCorp Vault or hosted SaaS secret managers?",
        a: "Enterprise vaults like HashiCorp Vault excel at dynamic leases, PKI, HSMs, and audited production workloads, but carry heavier operational setup. Hosted SaaS managers offer convenience, often with server-side decryption or paid self-hosting gates. Sotto focuses on lightweight developer ergonomics, strict client-side zero-knowledge encryption, and Apache-2.0 self-hosting with no plan limits.",
      },
      {
        q: "Should I replace my production secret manager with Sotto today?",
        a: "Not for critical production secrets yet. Sotto is pre-1.0 and has not undergone a third-party cryptographic audit. It is built to be evaluated openly today for development, staging, CI, and self-hosted personal or small-team workflows.",
      },
    ],
    citations: [
      "https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md",
      "https://github.com/getsotto/sotto/blob/main/SECURITY.md",
      "https://github.com/getsotto/sotto/blob/main/README.md",
    ],
    closingTitle: "Try Sotto locally before changing infrastructure",
    closingBody:
      "Start offline in under a minute, inspect the [threat model](https://github.com/getsotto/sotto/blob/main/THREAT-MODEL.md), or explore [self-hosted secret management](/self-hosted-secret-management).",
  },
];

export function guideBySlug(slug: string): SeoPageData | undefined {
  return guidePages.find((page) => page.slug === slug);
}
