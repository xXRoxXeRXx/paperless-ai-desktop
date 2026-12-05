/**
 * The design tokens the preview page shows, by group. The names are the CSS custom
 * properties in src/app.css; the page is a developer tool, so it shows them untranslated.
 */
export const tokenGroups = {
  surfaces: ["canvas", "sheet", "surface", "surface-2", "surface-3", "border", "border-strong"],
  text: ["text", "muted", "faint"],
  status: ["danger", "danger-soft", "warn", "warn-soft", "info", "info-soft", "success", "success-soft"],
  accent: ["accent", "accent-strong", "accent-soft", "accent-text", "accent-2", "on-accent"],
  shadows: ["shadow-sm", "shadow", "shadow-lg"],
} as const;

export const themes = ["light", "dark"] as const;
export type Theme = (typeof themes)[number];

export const accents = ["iris", "blue", "green", "orange"] as const;
export type Accent = (typeof accents)[number];

/** Applies theme and accent the way the app does: as data attributes on <html>. */
export function applyAppearance(root: HTMLElement, theme: Theme, accent: Accent): void {
  root.dataset.theme = theme;
  if (accent === "iris") delete root.dataset.accent;
  else root.dataset.accent = accent;
}
