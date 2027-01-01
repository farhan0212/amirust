export type ModuleId = 'watchlist' | 'chart' | 'backtest' | 'hasil' | 'riwayat';

export const MODULES: { id: ModuleId; label: string; icon: string }[] = [
  { id: 'watchlist', label: 'Watchlist', icon: 'W' },
  { id: 'chart', label: 'Chart', icon: 'C' },
  { id: 'backtest', label: 'Backtest', icon: 'B' },
  { id: 'hasil', label: 'Hasil', icon: 'H' },
  { id: 'riwayat', label: 'Riwayat', icon: 'R' },
];

export function moduleFromHash(hash: string): ModuleId {
  const h = (hash || '').replace(/^#\/?/, '').toLowerCase();
  const found = MODULES.find((m) => m.id === h);
  return found ? found.id : 'watchlist';
}

export function navigate(id: ModuleId) {
  const next = `#/${id}`;
  if (location.hash !== next) location.hash = next;
}
