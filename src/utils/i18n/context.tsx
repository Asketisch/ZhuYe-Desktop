/**
 * React Context —— 在 tree 顶层挂载 I18nProvider，组件用 useI18n() 拿 locale / t / tp。
 *
 * 启动时同步 <html lang>; 切换时写 localStorage。
 * 同时把 locale 同步给原生菜单 / 托盘(后端重建菜单,无需重启)。
 */
import React, { createContext, useCallback, useContext, useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';

import { DEFAULT_LOCALE, detectLocale, dictationLangFor, saveLocale } from './locale';
import { pluralize, t } from './lookup';
import type { Locale } from './types';
import type { LocaleKey } from './strings';
import { zhuye_set_menu_locale } from '@/utils/commands/harness/config';

export type I18nContextValue = {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  /** 静态 lookup,返回 string. */
  t: (key: LocaleKey, vars?: Record<string, string | number>) => string;
  /** plural helper. */
  tp: (key: LocaleKey, count: number, vars?: Record<string, string | number>) => string;
  /** 当前 locale 下的 dictation 语言代码. */
  dictationLang: string;
  /** 是否当前是中文. */
  isZh: boolean;
};

const I18nContext = createContext<I18nContextValue | null>(null);

export function I18nProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState<Locale>(detectLocale);

  // 同步 <html lang>.
  useEffect(() => {
    document.documentElement.setAttribute('lang', locale);
  }, [locale]);

  const setLocale = useCallback((next: Locale) => {
    setLocaleState(next);
    saveLocale(next);
  }, []);

  // 原生菜单 / 托盘语言跟随界面语言:挂载时同步一次(后端按此重建菜单),
  // 切换时再同步(后端落盘 + 立即重建,无需重启)。
  useEffect(() => {
    void zhuye_set_menu_locale(locale).catch(() => {
      /* 非 Tauri 环境 / 后端未就绪 → 忽略,菜单保持后端默认值 */
    });
  }, [locale]);

  const value = useMemo<I18nContextValue>(() => {
    return {
      locale,
      setLocale,
      t: (key, vars) => t(key, locale, vars),
      tp: (key, count, vars) => pluralize(key, locale, count, vars),
      dictationLang: dictationLangFor(locale),
      isZh: locale === 'zh-CN',
    };
  }, [locale, setLocale]);

  return React.createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18nContextValue {
  const value = useContext(I18nContext);
  if (!value) {
    // 测试/挂载前上下文的回退。
    return {
      locale: DEFAULT_LOCALE,
      setLocale: saveLocale,
      t: (key, vars) => t(key, DEFAULT_LOCALE, vars),
      tp: (key, count, vars) => pluralize(key, DEFAULT_LOCALE, count, vars),
      dictationLang: dictationLangFor(DEFAULT_LOCALE),
      isZh: false,
    };
  }
  return value;
}