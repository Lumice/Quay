const rgb = (h) => h.match(/[\da-f]{2}/gi).map((n) => parseInt(n, 16));
const mix = (a, b, t) =>
  "#" +
  rgb(a)
    .map((v, i) =>
      Math.round(v * (1 - t) + rgb(b)[i] * t)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("");
function luma(h) {
  const [r, g, b] = rgb(h)
    .map((n) => n / 255)
    .map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
const ratio = (a, b) =>
  (Math.max(luma(a), luma(b)) + 0.05) / (Math.min(luma(a), luma(b)) + 0.05);
function contrast(color, ...surfaces) {
  const target = luma(surfaces[0]) > 0.179 ? "#000000" : "#ffffff";
  for (let i = 0; i <= 100; i++) {
    const c = mix(color, target, i / 100);
    if (surfaces.every((s) => ratio(s, c) >= 4.5)) return c;
  }
  return target;
}
export function apply(mode, custom, palette) {
  const p = mode === "System" ? palette : {};
  const light = mode === "Light";
  const bg = p.window || (light ? "#e9edf0" : "#111417");
  const panel = p.panel || (light ? "#ffffff" : "#1a1e22");
  const field = mix(panel, bg, 0.63);
  const ink = contrast(
    p.text || (light ? "#18222b" : "#eff3f5"),
    panel,
    field,
    bg,
  );
  const accent =
    p.accent ||
    (mode !== "System" && custom) ||
    (light ? "#087354" : "#81e3c2");
  const active = mix(panel, accent, 0.115);
  const vars = {
    bg,
    panel,
    field,
    ink,
    accent,
    active,
    line: mix(panel, ink, 0.12),
    muted: contrast(mix(panel, ink, 0.64), panel, field, bg, active),
    on: contrast("#111417", accent),
    action: contrast(accent, panel, field, bg, active),
    hover: mix(panel, ink, 0.06),
    danger: contrast("#e78b83", panel, field, bg),
  };
  for (const [k, v] of Object.entries(vars))
    document.documentElement.style.setProperty("--" + k, v);
  document.documentElement.style.setProperty(
    "--font",
    p.font ? JSON.stringify(p.font) : '"Inter Variable"',
  );
  document.documentElement.style.colorScheme =
    luma(bg) > 0.3 ? "light" : "dark";
}
