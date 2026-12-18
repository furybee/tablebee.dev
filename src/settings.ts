import { reactive, toRef, watch } from 'vue'

export type Locale = 'fr' | 'en' | 'es' | 'pt' | 'de'
export const themes = ['tablebee', 'dark', 'night', 'dim', 'synthwave', 'luxury', 'light', 'retro', 'lemonade', 'cupcake', 'winter'] as const
export type Theme = typeof themes[number]
const lightThemes: readonly Theme[] = ['light', 'retro', 'lemonade', 'cupcake', 'winter']

interface AppSettings {
  locale: Locale
  theme: Theme
}

const storageKey = 'tablebee.settings'

function isLocale(value: unknown): value is Locale {
  return value === 'fr' || value === 'en' || value === 'es' || value === 'pt' || value === 'de'
}

function readLocale(): Locale {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storageKey) ?? 'null')
    if (saved && typeof saved === 'object' && 'locale' in saved && isLocale(saved.locale)) {
      return saved.locale
    }
  } catch { /* An unreadable preference can fall back to the previous setting. */ }

  try {
    const previous = localStorage.getItem('tablebee.locale')
    if (isLocale(previous)) return previous
  } catch { /* Storage is optional. */ }

  for (const language of navigator.languages) {
    const code = language.split('-')[0]
    if (isLocale(code)) return code
  }
  return 'en'
}

function readTheme(): Theme {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(storageKey) ?? 'null')
    if (saved && typeof saved === 'object' && 'theme' in saved && themes.includes(saved.theme as Theme)) return saved.theme as Theme
  } catch { /* Storage is optional. */ }
  return 'tablebee'
}

const settings = reactive<AppSettings>({ locale: readLocale(), theme: readTheme() })
export const locale = toRef(settings, 'locale')
export const theme = toRef(settings, 'theme')
export function isLightTheme(value: Theme) { return lightThemes.includes(value) }

watch(theme, (value) => {
  document.documentElement.dataset.theme = value
  document.documentElement.style.colorScheme = isLightTheme(value) ? 'light' : 'dark'
}, { immediate: true })

watch(settings, (value) => {
  try { localStorage.setItem(storageKey, JSON.stringify(value)) } catch { /* Storage is optional. */ }
}, { immediate: true })
