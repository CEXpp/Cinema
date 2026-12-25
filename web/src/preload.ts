// The media element owns a short, quota-limited playback window. Store complete
// fragmented MP4 segments separately. Nothing is persisted or shared across sessions.
export const TARGET = 300;
const MiB = 1024 * 1024;
const SAMPLE_MS = 5000;
// PlaybackMeter and the buffer policy work in decimal megabits per second.
export function megabytesPerSecond(mbps: number, playbackRate = 1) {
  return (mbps * playbackRate) / 8;
}

export function ahead(ranges: TimeRanges, at: number) {
  for (let i = 0; i < ranges.length; i++) {
    if (ranges.start(i) <= at + 0.04 && ranges.end(i) > at) return ranges.end(i) - at;
  }
  return 0;
}
// The queue, the demuxer's byte cache and the decoder's working window
// are separate. Allow for one complete keyframe group beyond the soft cap.
export function limits(
  ua: string,
  memory: number | undefined,
  touch: number,
  saveData: boolean,
  cores: number,
) {
  const tv =
    /smart[- ]?tv|hbbtv|tizen|webos|web0s|googletv|android tv|bravia|aft[a-z]|netcast|tv safari|\btv\b/i.test(
      ua,
    );
  const mobile = /android|iphone|ipad|mobile/i.test(ua) || (/macintosh/i.test(ua) && touch > 1);
  const small = (!!memory && memory <= 2) || (cores > 0 && cores <= 2);
  const compact = small || mobile || tv || saveData;
  const budget = saveData ? 16 : small || tv ? 32 : mobile ? 64 : memory && memory <= 4 ? 192 : 576;
  return {
    bytes: budget * MiB,
    inputCache: (compact ? 12 : 40) * MiB,
    window: compact ? 8 : 18,
    target: saveData ? 24 : TARGET,
    compact,
  };
}
export function deviceLimits() {
  const nav = navigator as Navigator & { deviceMemory?: number; connection?: { saveData?: boolean } };
  return limits(
    nav.userAgent,
    nav.deviceMemory,
    nav.maxTouchPoints,
    !!nav.connection?.saveData,
    nav.hardwareConcurrency,
  );
}
export function refillAt(ratio: number) {
  // Refill almost continuously on a marginal link. A fast connection can
  // take longer breaks without losing its safety margin.
  return ratio < 1.2 ? 294 : ratio < 2 ? 278 : 255;
}

export class PlaybackMeter {
  private buckets: { second: number; bytes: number }[] = [];
  private started = performance.now();
  private estimate = 0;
  private lastSample = 0;
  private lastRead = 0;
  private total = 0;
  private lastTotal = 0;
  queue?: SegmentQueue;
  readonly bitrate: number;
  constructor(bitrate: number) {
    this.bitrate = bitrate;
  }
  receive(bytes: number, now = performance.now()) {
    const second = Math.floor(now / 1000);
    const last = this.buckets.at(-1);
    if (last?.second === second) last.bytes += bytes;
    else {
      this.buckets.push({ second, bytes });
      if (this.buckets.length > 6) this.buckets.shift();
    }
    this.lastRead = now;
    this.total += bytes;
    const elapsed = now - (this.lastSample || this.started);
    if (elapsed >= 1000) {
      const rate = ((this.total - this.lastTotal) * 0.008) / elapsed;
      this.estimate = this.estimate ? this.estimate * 0.65 + rate * 0.35 : rate;
      this.lastTotal = this.total;
      this.lastSample = now;
    }
  }
  speed(now = performance.now()) {
    const threshold = Math.floor((now - SAMPLE_MS) / 1000);
    const bytes = this.buckets.reduce((n, b) => n + (b.second > threshold ? b.bytes : 0), 0);
    return (0.008 * bytes) / Math.max(1000, Math.min(SAMPLE_MS, now - this.started));
  }
  ratio(rate: number) {
    return this.bitrate > 0 ? this.estimate / (this.bitrate * rate) : 1;
  }
  waiting(now = performance.now()) {
    return now - (this.lastRead || this.started) > 1400;
  }
  seconds(el: HTMLVideoElement) {
    const loaded = ahead(el.buffered, el.currentTime);
    const q = this.queue;
    if (!q || !q.covers(el.currentTime + loaded)) return loaded;
    return Math.max(loaded, q.end - el.currentTime);
  }
}

function update(buffer: SourceBuffer, start: () => void) {
  return new Promise<void>((resolve, reject) => {
    const done = (e?: Event, err?: unknown) => {
      for (const type of ['updateend', 'error', 'abort']) buffer.removeEventListener(type, done);
      if (e?.type === 'updateend') resolve();
      else reject(err ?? Error('media segment'));
    };
    for (const type of ['updateend', 'error', 'abort']) buffer.addEventListener(type, done);
    try {
      start();
    } catch (err) {
      done(undefined, err);
    }
  });
}
const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

export class SegmentQueue {
  private segments: { start: number; blob: Blob }[] = [];
  private bytes = 0;
  private policy = deviceLimits();
  private limit = this.policy.bytes;
  private target = this.policy.target;
  private bytePaused = false;
  private yielded = performance.now();
  private paused = false;
  private quota = false;
  private timer = 0;
  private writing?: Promise<void>;
  private stopped = false;
  private mediaWindow = this.policy.window;
  private el: HTMLVideoElement;
  private buffer: SourceBuffer;
  private meter: PlaybackMeter;
  private fail: (err: unknown) => void;
  end = 0;
  constructor(
    el: HTMLVideoElement,
    buffer: SourceBuffer,
    meter: PlaybackMeter,
    fail: (err: unknown) => void,
    converting: boolean,
  ) {
    // Don't run an expensive software video encoder five minutes ahead.
    if (converting) this.target = this.policy.compact ? 10 : 24;
    this.el = el;
    this.buffer = buffer;
    this.meter = meter;
    this.fail = fail;
    meter.queue = this;
    this.timer = window.setInterval(() => this.pump(), 240);
  }
  covers(position: number) {
    return this.segments.length > 0 && this.segments[0]!.start <= position + 0.15 && position < this.end;
  }
  get limited() {
    return this.bytePaused || this.quota || (this.target < TARGET && this.paused);
  }
  push(start: number, end: number, parts: Uint8Array[]) {
    if (this.stopped) return;
    const blob = new Blob(parts as Uint8Array<ArrayBuffer>[]);
    this.segments.push({ start, blob });
    this.bytes += blob.size;
    this.end = Math.max(start, end);
    this.pump();
  }
  // Called only at fragment boundaries. Producer and consumer are independent
  // so a slow/stalled HTTP read never blocks playback of an already cached GOP.
  async throttle(signal: AbortSignal) {
    if (this.policy.compact && performance.now() - this.yielded > 24) {
      await sleep(14);
      this.yielded = performance.now();
    }
    while (!this.stopped) {
      signal.throwIfAborted();
      const at = this.el.currentTime;
      const seconds = this.end - at;
      const ratio = this.meter.ratio(this.el.playbackRate);
      const wake = refillAt(ratio) / TARGET;
      if (seconds >= this.target) this.paused = true;
      if (seconds <= this.target * wake) this.paused = false;
      if (this.bytes >= this.limit) this.bytePaused = true;
      if (this.bytes <= this.limit * wake) this.bytePaused = false;
      if (!this.paused && !this.bytePaused) return;
      if (!this.segments.length && !ahead(this.el.buffered, at)) return;
      await sleep(200);
    }
  }
  private pump() {
    if (this.stopped || this.writing || !this.segments.length) return;
    this.writing = this.consume()
      .catch((err) => {
        if (!this.stopped) this.fail(err);
      })
      .finally(() => {
        this.writing = undefined;
      });
  }
  private async consume() {
    while (!this.stopped && this.segments.length) {
      const at = this.el.currentTime;
      const left = ahead(this.el.buffered, at);
      const windowSize = Math.min(
        this.mediaWindow,
        Math.max(3, (this.policy.compact ? 112 : 320) / Math.max(1, this.meter.bitrate)),
      );
      if (left >= windowSize) return;
      const ranges = this.buffer.buffered;
      const keep = this.quota ? 1 : 10;
      if (ranges.length && ranges.start(0) < at - keep - 1) {
        await update(this.buffer, () => this.buffer.remove(0, at - keep));
        if (this.stopped) return;
      }
      // Every queued segment starts at a random access point. Skip obsolete
      // segments for seeks within the prefetched window without a new GET.
      while (this.segments.length > 1 && this.segments[1]!.start <= at - 0.05 && this.el.seeking) {
        this.bytes -= this.segments.shift()!.blob.size;
      }
      const part = this.segments[0]!;
      const data = await part.blob.arrayBuffer();
      if (this.stopped) return;
      try {
        await update(this.buffer, () => this.buffer.appendBuffer(data));
      } catch (err) {
        if (!(err instanceof DOMException && err.name === 'QuotaExceededError')) throw err;
        if (this.quota && left < 0.1 && (!ranges.length || ranges.start(0) >= at - 2)) throw err;
        this.quota = true;
        this.mediaWindow = Math.max(2, Math.min(this.mediaWindow / 2, left * 0.75));
        return;
      }
      this.quota = false;
      this.bytes -= this.segments.shift()!.blob.size;
    }
  }
  async drain(signal: AbortSignal) {
    while (!this.stopped && (this.segments.length || this.writing)) {
      signal.throwIfAborted();
      await sleep(100);
    }
  }
  async close() {
    this.stopped = true;
    clearInterval(this.timer);
    if (this.meter.queue === this) this.meter.queue = undefined;
    await this.writing;
    this.segments = [];
    this.bytes = 0;
  }
}
export async function clearWindow(buffer: SourceBuffer) {
  if (buffer.buffered.length) await update(buffer, () => buffer.remove(0, Infinity));
}
