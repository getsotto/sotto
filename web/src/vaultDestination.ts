export type VaultDestination =
  | { kind: "members"; orgId: string }
  | { kind: "environment"; orgId: string; envId: string; campaignId?: string };

// Match the opaque identifier alphabet accepted by the sync API. Only these local
// paths may survive OAuth. Never forward arbitrary return URLs, queries or fragments.
export function vaultDestination(path: string): VaultDestination | null {
  const match = /^\/app\/orgs\/([A-Za-z0-9_-]{1,128})\/(members|environments\/([A-Za-z0-9_-]{1,128})(?:\/grant-inventory\/([0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}))?)$/.exec(path);
  if (!match || match[0] !== path) return null;
  return match[3] ? { kind: "environment", orgId: match[1], envId: match[3], ...(match[4] && { campaignId: match[4] }) }
    : { kind: "members", orgId: match[1] };
}

export function loginDestination(path: string | null): string {
  return path !== null && (path === "/cloud" || vaultDestination(path) !== null) ? path : "/app";
}
