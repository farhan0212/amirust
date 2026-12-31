export function formatDate(tsMs: number): string {
  const d = new Date(tsMs);
  const y = d.getUTCFullYear();
  const m = String(d.getUTCMonth() + 1).padStart(2, '0');
  const day = String(d.getUTCDate()).padStart(2, '0');
  return `${y}-${m}-${day}`;
}

export function formatDateShort(tsMs: number): string {
  const d = new Date(tsMs);
  const day = String(d.getUTCDate()).padStart(2, '0');
  const m = String(d.getUTCMonth() + 1).padStart(2, '0');
  return `${day}/${m}/${d.getUTCFullYear()}`;
}

export function fmtIdr(v: number | null | undefined, digits = 0): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  const sign = v < 0 ? '-' : '';
  const abs = Math.abs(v);
  const s = abs.toLocaleString('id-ID', { minimumFractionDigits: digits, maximumFractionDigits: digits });
  return `${sign}Rp ${s}`;
}

export function fmtNum(v: number | null | undefined, digits = 2): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  return v.toLocaleString('id-ID', { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

export function fmtPct(v: number | null | undefined, digits = 2): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  const s = (v * 100).toLocaleString('id-ID', { minimumFractionDigits: digits, maximumFractionDigits: digits });
  return `${v > 0 ? '+' : ''}${s}%`;
}

export function fmtPctPlain(v: number | null | undefined, digits = 2): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return '—';
  return `${(v * 100).toLocaleString('id-ID', { minimumFractionDigits: digits, maximumFractionDigits: digits })}%`;
}

export function fmtCompactIdr(v: number): string {
  const abs = Math.abs(v);
  if (abs >= 1e12) return `Rp ${fmtNum(v / 1e12, 2)} T`;
  if (abs >= 1e9) return `Rp ${fmtNum(v / 1e9, 2)} M`;
  if (abs >= 1e6) return `Rp ${fmtNum(v / 1e6, 1)} jt`;
  if (abs >= 1e3) return `Rp ${fmtNum(v / 1e3, 1)} rb`;
  return `Rp ${fmtNum(v, 0)}`;
}

export function fmtDateTime(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${d.getFullYear()} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function toneClass(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return 'muted';
  if (v > 0) return 'pos';
  if (v < 0) return 'neg';
  return 'muted';
}