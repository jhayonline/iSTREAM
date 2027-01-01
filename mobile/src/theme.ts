/** The same palette as the web client (client/input.css). The app is dark only. */
export const colors = {
  ink: "#0d0b12",
  panel: "#16131d",
  raised: "#201c2a",
  line: "#2e293b",
  accent: "#ff5c7a",
  fg: "#f3f1f7",
  dim: "#a39db3",
  danger: "#ff6b5e",
  warn: "#ffc857",
} as const;

export const space = { xs: 4, sm: 8, md: 12, lg: 16, xl: 24, xxl: 32 } as const;
export const radius = { sm: 8, md: 12, lg: 16, pill: 999 } as const;
