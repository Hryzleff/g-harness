import { clsx, type ClassValue } from "clsx";
import { twMerge } from "tailwind-merge";
import { getLocale, t, type Locale } from "./i18n";

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}

function intlLocale(locale: Locale = getLocale()): string {
  return locale === "ru" ? "ru-RU" : "en-US";
}

export function relativeTime(iso: string, locale: Locale = getLocale()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  const diff = (date.getTime() - Date.now()) / 1000;
  const abs = Math.abs(diff);
  if (abs < 60) return t("utils.time.justNow", undefined, locale);
  if (abs < 3600) {
    const count = Math.max(1, Math.round(abs / 60));
    return diff <= 0
      ? t("utils.time.minutesAgo", { count }, locale)
      : t("utils.time.inMinutes", { count }, locale);
  }
  if (abs < 86_400) {
    const count = Math.max(1, Math.round(abs / 3600));
    return diff <= 0
      ? t("utils.time.hoursAgo", { count }, locale)
      : t("utils.time.inHours", { count }, locale);
  }
  if (abs < 604_800) {
    const count = Math.max(1, Math.round(abs / 86_400));
    return diff <= 0
      ? t("utils.time.daysAgo", { count }, locale)
      : t("utils.time.inDays", { count }, locale);
  }
  return date.toLocaleDateString(intlLocale(locale), { day: "numeric", month: "short" });
}

export function formatTime(iso: string, locale: Locale = getLocale()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString(intlLocale(locale), { hour: "2-digit", minute: "2-digit" });
}

/** Compact token count: 8600 -> 8.6k, 1_000_000 -> 1.0M. */
export function formatCompact(value: number): string {
  if (!Number.isFinite(value) || value <= 0) return "0";
  if (value < 1_000) return String(Math.round(value));
  if (value < 100_000) return `${(value / 1_000).toFixed(1)}k`;
  if (value < 1_000_000) return `${Math.round(value / 1_000)}k`;
  return `${(value / 1_000_000).toFixed(1)}M`;
}

/** Share of a context window; tiny but non-zero values stay visible. */
export function formatShare(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return "—";
  if (value <= 0) return "0%";
  if (value < 0.1) return "<0.1%";
  if (value < 1) return `${value.toFixed(1)}%`;
  return `${Math.round(value)}%`;
}

export function formatNumber(value: unknown, locale: Locale = getLocale()): string {
  if (typeof value === "number" && Number.isFinite(value)) {
    return new Intl.NumberFormat(intlLocale(locale), { maximumFractionDigits: 2 }).format(value);
  }
  return value == null ? "—" : String(value);
}

export function formatBytes(size: number, locale: Locale = getLocale()): string {
  if (!size) return "—";
  const units = [
    t("utils.bytes.b", undefined, locale),
    t("utils.bytes.kb", undefined, locale),
    t("utils.bytes.mb", undefined, locale),
    t("utils.bytes.gb", undefined, locale),
  ];
  let value = size;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${value.toFixed(index === 0 ? 0 : 1)} ${units[index]}`;
}

export function initials(name: string): string {
  return name
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() ?? "")
    .join("");
}

export function truncate(text: string, length = 64): string {
  if (text.length <= length) return text;
  return `${text.slice(0, length).trimEnd()}…`;
}

export function plural(count: number, forms: [string, string, string]): string {
  const abs = Math.abs(count) % 100;
  const last = abs % 10;
  if (abs > 10 && abs < 20) return forms[2];
  if (last > 1 && last < 5) return forms[1];
  if (last === 1) return forms[0];
  return forms[2];
}

const SECRET_KEY = /pass(word)?|secret|token|api[-_]?key|credential|auth/i;

export function maskArgs(args: Record<string, unknown>): Record<string, unknown> {
  const walk = (value: unknown): unknown => {
    if (Array.isArray(value)) return value.map(walk);
    if (value && typeof value === "object") {
      return Object.fromEntries(
        Object.entries(value as Record<string, unknown>).map(([key, item]) =>
          SECRET_KEY.test(key) ? [key, "••••••••"] : [key, walk(item)],
        ),
      );
    }
    return value;
  };
  return walk(args) as Record<string, unknown>;
}

export function toCsv(columns: string[], rows: unknown[][]): string {
  const escape = (value: unknown) => {
    const text = value == null ? "" : String(value);
    return /[";\n]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
  };
  return [columns.map(escape).join(";"), ...rows.map((row) => row.map(escape).join(";"))].join(
    "\n",
  );
}

export function downloadCsv(name: string, columns: string[], rows: unknown[][]) {
  const blob = new Blob([`\uFEFF${toCsv(columns, rows)}`], { type: "text/csv;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = name.endsWith(".csv") ? name : `${name}.csv`;
  anchor.click();
  URL.revokeObjectURL(url);
}

export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    try {
      const area = document.createElement("textarea");
      area.value = text;
      area.style.position = "fixed";
      area.style.opacity = "0";
      area.style.pointerEvents = "none";
      document.body.appendChild(area);
      area.select();
      const ok = document.execCommand("copy");
      document.body.removeChild(area);
      return ok;
    } catch {
      return false;
    }
  }
}
