// Decode text on the playback device. Never upload local files.
export function decodeText(bytes: ArrayBuffer): string {
  const b = new Uint8Array(bytes);
  if (b[0] === 0xff && b[1] === 0xfe) return new TextDecoder('utf-16le').decode(b);
  if (b[0] === 0xfe && b[1] === 0xff) return new TextDecoder('utf-16be').decode(b);
  try {
    return new TextDecoder('utf-8', { fatal: true }).decode(b);
  } catch {
    return new TextDecoder('gb18030', { fatal: true }).decode(b);
  }
}
function seconds(value: string) {
  const t = value.replace(',', '.').split(':').map(Number);
  return t.reduce((n, v) => n * 60 + v, 0);
}
function stamp(seconds: number) {
  const t = Math.max(0, Math.round(seconds * 1000));
  return (
    [Math.floor(t / 3600000), Math.floor(t / 60000) % 60, Math.floor(t / 1000) % 60]
      .map((n) => String(n).padStart(2, '0'))
      .join(':') +
    '.' +
    String(t % 1000).padStart(3, '0')
  );
}
function dialogue(input: string) {
  let inEvents = false,
    fields = [
      'layer',
      'start',
      'end',
      'style',
      'name',
      'marginl',
      'marginr',
      'marginv',
      'effect',
      'text',
    ];
  const lines: string[] = [];
  for (const line of input.split('\n')) {
    if (/^\s*\[/.test(line)) {
      inEvents = line.trim().toLowerCase() === '[events]';
      continue;
    }
    if (!inEvents) continue;
    if (/^format:/i.test(line)) {
      fields = line
        .slice(7)
        .toLowerCase()
        .split(',')
        .map((x) => x.trim());
      continue;
    }
    if (!/^dialogue:/i.test(line) || fields.at(-1) !== 'text' || fields.length < 3) continue;
    const parts = line.slice(9).split(',');
    const start = parts[fields.indexOf('start')]?.trim();
    const end = parts[fields.indexOf('end')]?.trim();
    if (!start || !end || !Number.isFinite(seconds(start)) || !Number.isFinite(seconds(end))) continue;
    const content = parts.slice(fields.length - 1).join(',');
    // Skip vector drawings. Preserve only dialogue, punctuation and line breaks.
    if (/\{[^}]*\\p[1-9]/.test(content)) continue;
    const plain = content
      .replace(/\{[^{}]*\}/g, '')
      .replace(/\\[nN]/g, '\n')
      .replace(/\\h/g, ' ')
      .replace(/\n+/g, '\n')
      .trim()
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;');
    if (plain) lines.push(stamp(seconds(start)) + ' --> ' + stamp(seconds(end)) + '\n' + plain);
  }
  return lines.join('\n\n');
}
export function toVtt(input: string, delay = 0): string {
  if (!Number.isFinite(delay) || Math.abs(delay) > 60) throw Error('字幕偏移超出范围');
  let text = input
    .replace(/^\uFEFF/, '')
    .replace(/\r\n?/g, '\n')
    .trim();
  if (/^\s*\[events\]\s*$/im.test(text)) text = dialogue(text);
  let count = 0;
  text = text.replace(
    /^((?:\d+:)?\d{1,2}:\d{2}[.,]\d{1,3})[ \t]*-->[ \t]*((?:\d+:)?\d{1,2}:\d{2}[.,]\d{1,3})/gm,
    (_, a: string, b: string) => {
      const start = Math.max(0, seconds(a) + delay),
        end = seconds(b) + delay;
      if (!Number.isFinite(start) || !Number.isFinite(end) || end <= start) return 'NOTE skipped';
      count++;
      return stamp(start) + ' --> ' + stamp(end);
    },
  );
  if (!count) throw Error('未找到字幕时间轴');
  return text.startsWith('WEBVTT') ? text : 'WEBVTT\n\n' + text;
}
