import * as api from '../../lib/api';
import { builtinPets } from './builtins';

// ':' is not a valid character in a file-backed pack ID. Keep existing
// installations first so upgrading does not silently change the current pet.
export function isBuiltinPet(id: string) {
  return builtinPets.some(pack => pack.id === id);
}

export async function scanCompanionPacks(): Promise<api.CompanionPackCatalog> {
  const catalog = await api.scanCompanionPacks();
  return {
    packs: [...(catalog?.packs ?? []), ...builtinPets],
    errors: catalog?.errors ?? [],
  };
}

export function readCompanionAsset(petId: string, contentHash: string): Promise<api.CompanionAssetData> {
  const pet = builtinPets.find(pack => pack.id === petId && pack.contentHash === contentHash);
  if (pet) return Promise.resolve({ contentHash, dataUrl: pet.spritesheetPath });
  return api.readCompanionAsset(petId, contentHash);
}
