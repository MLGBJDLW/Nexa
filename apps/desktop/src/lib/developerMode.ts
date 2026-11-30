import { useCallback, useEffect, useState } from 'react';

const STORAGE_KEY = 'nexa-developer-mode';
const CHANGE_EVENT = 'nexa-developer-mode-change';

function storedMode(): boolean | null {
  try {
    const value = localStorage.getItem(STORAGE_KEY);
    return value === null ? null : value === 'true';
  } catch {
    return null;
  }
}

export function getDeveloperMode(): boolean {
  return storedMode() ?? false;
}

export function setDeveloperMode(enabled: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, String(enabled));
  } catch {
    // Storage can be unavailable in hardened webviews.
  }
  window.dispatchEvent(new CustomEvent<boolean>(CHANGE_EVENT, { detail: enabled }));
}

export function useDeveloperModePreference(): [boolean | null, (enabled: boolean) => void] {
  const [enabled, setEnabled] = useState(storedMode);
  useEffect(() => {
    const onChange = (event: Event) => {
      setEnabled((event as CustomEvent<boolean>).detail ?? storedMode());
    };
    window.addEventListener(CHANGE_EVENT, onChange);
    return () => window.removeEventListener(CHANGE_EVENT, onChange);
  }, []);
  const update = useCallback((next: boolean) => {
    setDeveloperMode(next);
    setEnabled(next);
  }, []);
  return [enabled, update];
}


export function useDeveloperMode(): [boolean, (enabled: boolean) => void] {
  const [preference, setPreference] = useDeveloperModePreference();
  return [preference ?? false, setPreference];
}
