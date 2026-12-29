export type User = { name: string; private: boolean; request: boolean; admin: boolean; discover?: boolean };
export type Film = {
  id: string;
  title: string;
  original?: string;
  year?: number;
  rating?: number;
  genres?: string[];
  overview?: string;
  type: string;
  series?: string;
  season?: number;
  episode?: number;
  cast?: string[];
  created?: string;
  lastPlayed?: string;
  tags?: string[];
  height?: number;
  codec?: string;
  size?: number;
  poster: boolean;
  backdrop: boolean;
  duration: number;
  position: number;
  favorite: boolean;
  played: boolean;
};
export type Source = {
  id: string;
  name: string;
  codec: string;
  container: string;
  height: number;
  size: number;
  audio?: {
    codec: string | null;
    channels: number | null;
    language: string | null;
    label: string | null;
    default: boolean;
  }[];
  subs: { index: number; title: string }[];
};
export type Playback = { sid: string; item: Film; sources: Source[] };
export type Page = { items: Film[]; total: number };

export async function api<T>(
  url: string,
  body?: unknown,
  method = body === undefined ? 'GET' : 'POST',
  keepalive = false,
): Promise<T> {
  const res = await fetch('/api/' + url, {
    method,
    keepalive,
    headers: body === undefined ? {} : { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (res.status === 401 && url !== 'session') window.dispatchEvent(new Event('signedout'));
  if (res.status === 204) return undefined as T;
  const data = await res.json().catch(() => null);
  if (!res.ok) throw Error(data?.error || '请求失败，请稍后重试');
  return data as T;
}
export const art = (f: Film, large = false) =>
  '/api/art/' + f.id + '/' + (large && f.backdrop ? 'Backdrop' : 'Primary');
export const title = (f: Film) =>
  f.series ? f.series + ' · S' + f.season + ' E' + f.episode + ' ' + f.title : f.title;
export function clock(t: number) {
  if (!Number.isFinite(t) || t < 0) return '00:00';
  const a = [Math.floor(t / 60) % 60, Math.floor(t % 60)].map((n) => String(n).padStart(2, '0'));
  if (t >= 3600) a.unshift(String(Math.floor(t / 3600)));
  return a.join(':');
}
export const percent = (f: Film) => Math.min(100, (100 * f.position) / (f.duration || 1));
export const size = (n: number) =>
  !n
    ? '0 B'
    : n < 1048576
      ? (n / 1024).toFixed(1) + ' KiB'
      : n < 1073741824
        ? (n / 1048576).toFixed(1) + ' MiB'
        : (n / 1073741824).toFixed(2) + ' GiB';
export const errorText = (e: unknown) => (e instanceof Error ? e.message : '暂时无法连接服务器');
