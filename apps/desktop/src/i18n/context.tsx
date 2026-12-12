import { createContext, useContext, useEffect, useState, useCallback, useMemo, type ReactNode } from 'react';
import { StartupSplash } from '../components/ui/StartupSplash';
import type { Locale, TranslationKeys } from './types';
import { updateTrayMenu } from '../lib/api';

import { retry as zhCNRetry } from './locales/zh-CN/common.json';
import { retry as enRetry } from './locales/en/common.json';
import { retry as jaRetry } from './locales/ja/common.json';
import { retry as koRetry } from './locales/ko/common.json';
import { retry as zhTWRetry } from './locales/zh-TW/common.json';
import { retry as frRetry } from './locales/fr/common.json';
import { retry as deRetry } from './locales/de/common.json';
import { retry as esRetry } from './locales/es/common.json';
import { retry as ptRetry } from './locales/pt/common.json';
import { retry as ruRetry } from './locales/ru/common.json';

// Keep retry accessible even when both lazy language chunks fail to load.
const retryLabels: Record<Locale, string> = {
  'zh-CN': zhCNRetry, 'en': enRetry, 'ja': jaRetry, 'ko': koRetry, 'zh-TW': zhTWRetry,
  fr: frRetry, de: deRetry, es: esRetry, pt: ptRetry, ru: ruRetry,
};
const localeLoaders: Record<Locale, () => Promise<TranslationKeys>> = {
  'zh-CN': () => import('./locales/zh-CN').then((module) => module.zhCN),
  en: () => import('./locales/en').then(module => module.en),
  ja: () => import('./locales/ja').then((module) => module.ja),
  ko: () => import('./locales/ko').then((module) => module.ko),
  'zh-TW': () => import('./locales/zh-TW').then((module) => module.zhTW),
  fr: () => import('./locales/fr').then((module) => module.fr),
  de: () => import('./locales/de').then((module) => module.de),
  es: () => import('./locales/es').then((module) => module.es),
  pt: () => import('./locales/pt').then((module) => module.pt),
  ru: () => import('./locales/ru').then((module) => module.ru),
};

const STORAGE_KEY = 'nexa-locale';

function isSupportedLocale(value: string): value is Locale {
  return Object.prototype.hasOwnProperty.call(localeLoaders, value);
}

function detectLocale(): Locale {
  const saved = localStorage.getItem(STORAGE_KEY);
  if (saved && isSupportedLocale(saved)) return saved;

  const browserLang = navigator.language;
  if (browserLang.startsWith('zh-TW') || browserLang.startsWith('zh-Hant')) return 'zh-TW';
  if (browserLang.startsWith('zh')) return 'zh-CN';
  if (browserLang.startsWith('ja')) return 'ja';
  if (browserLang.startsWith('ko')) return 'ko';
  if (browserLang.startsWith('fr')) return 'fr';
  if (browserLang.startsWith('de')) return 'de';
  if (browserLang.startsWith('es')) return 'es';
  if (browserLang.startsWith('pt')) return 'pt';
  if (browserLang.startsWith('ru')) return 'ru';
  return 'en';
}

/** Warm just the current translation chunk while the native host starts.
 * The provider below owns fallbacks, retries and any later locale change. */
export function preloadLocale() {
  void localeLoaders[detectLocale()]().catch(() => {});
}

interface I18nContextType {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: keyof TranslationKeys, params?: Record<string, string | number>) => string;
  availableLocales: { code: Locale; name: string }[];
}

const I18nContext = createContext<I18nContextType>(null!);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(detectLocale);
  const [translations, setTranslations] = useState<{ locale: Locale; keys: TranslationKeys }>();
  const [failed, setFailed] = useState(false);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    document.documentElement.lang = locale;
    void updateTrayMenu(locale).catch(() => {
      // Browser-only tests and the first webview tick can run without Tauri.
      // The next locale effect or application launch will synchronize again.
    });
  }, [locale]);

  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const keys = await localeLoaders[locale]().catch(error => {
          if (locale === 'en') throw error;
          return localeLoaders.en();
        });
        if (!cancelled) { setFailed(false); setTranslations({ locale, keys }); }
      } catch {
        if (!cancelled) setFailed(true);
      }
    };
    void load();
    return () => { cancelled = true; };
  }, [locale, attempt]);

  const setLocale = useCallback((l: Locale) => {
    setLocaleState(l);
    localStorage.setItem(STORAGE_KEY, l);
  }, []);

  const t = useCallback((key: keyof TranslationKeys, params?: Record<string, string | number>) => {
    const text = translations?.keys[key] ?? key;
    return params ? text.replace(/\{\{\s*([\w.-]+)\s*\}\}|\{([\w.-]+)\}/g, (placeholder, double, single) => {
      const name = double ?? single;
      return Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : placeholder;
    }) : text;
  }, [translations]);

  const availableLocales = useMemo<I18nContextType['availableLocales']>(() => [
    { code: 'zh-CN', name: '简体中文' },
    { code: 'zh-TW', name: '繁體中文' },
    { code: 'en', name: 'English' },
    { code: 'ja', name: '日本語' },
    { code: 'ko', name: '한국어' },
    { code: 'fr', name: 'Français' },
    { code: 'de', name: 'Deutsch' },
    { code: 'es', name: 'Español' },
    { code: 'pt', name: 'Português' },
    { code: 'ru', name: 'Русский' },
  ], []);
  const contextValue = useMemo<I18nContextType>(
    () => ({ locale, setLocale, t, availableLocales }),
    [locale, setLocale, t, availableLocales],
  );

  if (!translations) return <StartupSplash>
    {failed ? <button onClick={() => { setFailed(false); setAttempt(n => n + 1); }}>{retryLabels[locale]}</button> : null}
  </StartupSplash>;
  return (
    <I18nContext.Provider value={contextValue}>
      {children}
    </I18nContext.Provider>
  );
}

export function useTranslation() {
  return useContext(I18nContext);
}
