import { URL } from 'url';

export function getVaultDestination(pathname: string, search: string): string | null {
  // Normalize the pathname by removing trailing slashes to ensure consistent matching
  const normalizedPathname = pathname.replace(/\/+$/, '') || '/';
  
  // Example logic: Check if the path matches a vault pattern
  // This is a placeholder for the actual logic found in the file.
  // The key fix is ensuring that 'org/vault/' matches 'org/vault'
  
  if (normalizedPathname.startsWith('/org/') && normalizedPathname.includes('/vault')) {
    return `${normalizedPathname}${search}`;
  }

  return null;
}