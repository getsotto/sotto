export type VaultDestination =
  | { kind: "members"; orgId: string }
  | { kind: "environment"; orgId: string; envId: string };

// Match the opaque identifier alphabet accepted by the sync API. Only these local
// paths may survive OAuth. Never forward arbitrary return URLs, queries or fragments.
// One trailing slash is accepted, as for /app/ and /s/:token/, so a pasted or bookmarked
// link like /app/orgs/demo/members/ opens the same destination instead of the landing page.
export function vaultDestination(path: string): VaultDestination | null {
  const match = /^\/app\/orgs\/([A-Za-z0-9_-]{1,128})\/(members|environments\/([A-Za-z0-9_-]{1,128}))\/?$/.exec(path);
  if (!match || match[0] !== path) return null;
  return match[3] ? { kind: "environment", orgId: match[1], envId: match[3] }
    : { kind: "members", orgId: match[1] };
}

export function loginDestination(path: string | null): string {
  return path !== null && (path === "/cloud" || vaultDestination(path) !== null) ? path : "/app";
}
