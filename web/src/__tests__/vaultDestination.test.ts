import { getVaultDestination } from '../vaultDestination';

describe('getVaultDestination', () => {
  it('should handle trailing slashes in vault URLs', () => {
    expect(getVaultDestination('/org/test/vault/', '?token=abc')).toBe('/org/test/vault?token=abc');
    expect(getVaultDestination('/org/test/vault', '?token=abc')).toBe('/org/test/vault?token=abc');
  });

  it('should return null for non-vault URLs', () => {
    expect(getVaultDestination('/home', '')).toBeNull();
  });
});