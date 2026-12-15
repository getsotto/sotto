import { join } from "node:path";

// Playwright matches absolute paths and treats string patterns as recursive globs.
// Match only the two files directly under e2e, even if the checkout path contains regex characters.
export const testDir = join(import.meta.dirname, "e2e");

function rootSpec(filename: string) {
  const path = join(testDir, filename);
  return new RegExp(`^${path.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}$`);
}

export const stripeSpec = rootSpec("stripe.spec.ts");
export const stripeClockSpec = rootSpec("stripe-test-clock.spec.ts");
