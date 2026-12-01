import { createContext, useCallback, useContext } from 'react';
import surfaces from '../../../../../crates/core/assets/package-settings-surfaces.json';
import type { TranslationKey } from '../../i18n';

export type SettingsSurfaceId = keyof typeof surfaces;
export const SettingsSurfaceContext = createContext<{ id: SettingsSurfaceId; visit: string } | null>(null);

export function packageSettingsSurface(id: string | null, developerMode: boolean) {
  if (!id || !Object.prototype.hasOwnProperty.call(surfaces, id) || (id === 'agent-quality' && !developerMode)) return null;
  const key = id as SettingsSurfaceId;
  const { route, label } = surfaces[key];
  return { id: key, label: label as TranslationKey, route,
    href: route.startsWith('/settings?') ? `${route}&surface=${key}` : route };
}

export function useSettingsSurface<T extends HTMLElement>(id?: SettingsSurfaceId) {
  const current = useContext(SettingsSurfaceContext);
  const target = current?.id === id ? current : null;
  const ref = useCallback((element: T | null) => {
    if (target && element) {
      element.focus({ preventScroll: true });
      element.scrollIntoView({ block: 'nearest' });
    }
  }, [target]);
  return { target, ref };
}
