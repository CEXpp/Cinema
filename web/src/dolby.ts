// The browser reads a single range stream, copies compressed video packets
// unchanged and mixes the embedded Dolby soundtrack to stereo for MSE.
import {
  AudioSampleSink,
  AudioSampleSource,
  EncodedPacketSink,
  EncodedVideoPacketSource,
  Input,
  MATROSKA,
  MP4,
  Mp4OutputFormat,
  NullTarget,
  Output,
  UrlSource,
  canEncodeAudio,
  type InputAudioTrack,
  type InputVideoTrack,
} from 'mediabunny';
import { registerAc3Decoder } from '@mediabunny/ac3';

Reflect.set(globalThis, Symbol.for('@mediabunny/ac3:workerUrl'), '/assets/dolby.worker.js');
registerAc3Decoder();

function waitForUpdate(buffer: SourceBuffer, start: () => void) {
  return new Promise<void>((resolve, reject) => {
    const done = (event?: Event) => {
      for (const type of ['updateend', 'error', 'abort']) buffer.removeEventListener(type, done);
      if (event?.type === 'updateend') resolve();
      else reject(new Error('media segment'));
    };
    for (const type of ['updateend', 'error', 'abort']) buffer.addEventListener(type, done);
    try {
      start();
    } catch {
      done();
    }
  });
}

function buffered(el: HTMLVideoElement, position: number) {
  for (let i = 0; i < el.buffered.length; i++) {
    if (el.buffered.start(i) <= position && el.buffered.end(i) > position) return true;
  }
  return false;
}

async function render(
  el: HTMLVideoElement,
  buffer: SourceBuffer,
  video: InputVideoTrack,
  audio: InputAudioTrack,
  encoder: 'opus' | 'aac',
  position: number,
  signal: AbortSignal,
) {
  const packets = new EncodedPacketSink(video);
  const samples = new AudioSampleSink(audio);
  const key =
    (position > 0 ? await packets.getKeyPacket(position) : null) ?? (await packets.getFirstKeyPacket());
  const config = await video.getDecoderConfig();
  const codec = await video.getCodec();
  if (!key || !config || !codec) throw Error('missing keyframe');
  signal.throwIfAborted();
  if (buffer.buffered.length) {
    await waitForUpdate(buffer, () => buffer.remove(0, Infinity));
  }
  signal.throwIfAborted();
  const base = Math.max(0, key.timestamp);
  buffer.timestampOffset = base;
  const pending: Uint8Array[] = [];
  const emit = (bytes: Uint8Array) => {
    pending.push(bytes);
  };
  const output = new Output({
    format: new Mp4OutputFormat({
      fastStart: 'fragmented',
      minimumFragmentDuration: 1,
      onFtyp: emit,
      onMoov: emit,
      onMoof: emit,
      onMdat: emit,
    }),
    target: new NullTarget(),
  });
  const picture = new EncodedVideoPacketSource(codec);
  const sound = new AudioSampleSource({
    codec: encoder,
    bitrate: 192000,
    transform: { numberOfChannels: 2, sampleRate: 48000 },
  });
  output.addVideoTrack(picture);
  output.addAudioTrack(sound);
  const flush = async () => {
    while (pending.length) {
      signal.throwIfAborted();
      const data = pending.shift()!;
      if (buffer.buffered.length && buffer.buffered.start(0) < el.currentTime - 25) {
        await waitForUpdate(buffer, () => buffer.remove(0, el.currentTime - 12));
      }
      signal.throwIfAborted();
      await waitForUpdate(buffer, () => buffer.appendBuffer(data as Uint8Array<ArrayBuffer>));
    }
  };
  const decoded = samples.samples(base);
  try {
    await output.start();
    let sample = await decoded.next();
    if (sample.done) throw Error('no audio');
    let first = true,
      audioClosed = false;
    try {
      for await (const packet of packets.packets(key)) {
        signal.throwIfAborted();
        // Keep both sources near the playback clock, including while paused.
        while (
          packet.timestamp > Math.max(position, el.currentTime) + 22 &&
          buffered(el, el.currentTime)
        ) {
          await new Promise((resolve) => setTimeout(resolve, 160));
          signal.throwIfAborted();
        }
        while (!sample.done && sample.value.timestamp <= packet.timestamp + 0.1) {
          signal.throwIfAborted();
          const frame = sample.value;
          frame.setTimestamp(Math.max(0, frame.timestamp - base));
          await sound.add(frame);
          frame.close();
          sample = await decoded.next();
        }
        if (sample.done && !audioClosed) {
          sound.close();
          audioClosed = true;
        }
        await picture.add(
          packet.clone({ timestamp: Math.max(0, packet.timestamp - base) }),
          first ? { decoderConfig: config } : undefined,
        );
        first = false;
        await flush();
      }
    } finally {
      if (!sample.done) sample.value.close();
    }
    signal.throwIfAborted();
    await output.finalize();
    await flush();
  } finally {
    await decoded.return();
    if (output.state === 'started') await output.cancel();
  }
}

export function playDolby(
  el: HTMLVideoElement,
  url: string,
  track: number,
  start: number,
  length: number,
  onError: (error: unknown) => void,
) {
  const mse = new MediaSource();
  const src = URL.createObjectURL(mse);
  const input = new Input({
    formats: [MATROSKA, MP4],
    source: new UrlSource(url, {
      maxCacheSize: 64 * 1024 * 1024,
      parallelism: 2,
      getRetryDelay: (n) => (n < 2 ? 0.5 : null),
    }),
  });
  let disposed = false;
  let current: AbortController | undefined;
  let chain = Promise.resolve();
  const failed = (err: unknown) => {
    if (!disposed) onError(err);
  };
  const init = async () => {
    const video = await input.getPrimaryVideoTrack();
    const audio = (await input.getAudioTracks())[track];
    if (!video || !audio || !(await audio.canDecode())) throw Error('unsupported audio');
    const duration = (await input.getDurationFromMetadata()) ?? length;
    const vcodec = await video.getCodecParameterString();
    const mime = (a: string) => 'video/mp4; codecs="' + vcodec + ', ' + a + '"';
    const options = { numberOfChannels: 2, sampleRate: 48000, bitrate: 192000 };
    const opus = MediaSource.isTypeSupported(mime('opus')) && (await canEncodeAudio('opus', options));
    if (
      !opus &&
      !(MediaSource.isTypeSupported(mime('mp4a.40.2')) && (await canEncodeAudio('aac', options)))
    )
      throw Error('audio encoder');
    if (disposed) return;
    const buffer = mse.addSourceBuffer(mime(opus ? 'opus' : 'mp4a.40.2'));
    mse.duration = duration;
    const begin = (target: number) => {
      current?.abort();
      const controller = (current = new AbortController());
      chain = chain.then(async () => {
        if (controller.signal.aborted) return;
        try {
          await render(el, buffer, video, audio, opus ? 'opus' : 'aac', target, controller.signal);
          if (!controller.signal.aborted && mse.readyState === 'open') mse.endOfStream();
        } catch (err) {
          if (!controller.signal.aborted) failed(err);
        }
      });
    };
    let initial = true;
    let pendingSeek = 0;
    life.signal.addEventListener('abort', () => clearTimeout(pendingSeek), { once: true });
    el.addEventListener(
      'seeking',
      () => {
        const pos = el.currentTime;
        clearTimeout(pendingSeek);
        if (!buffered(el, pos) && !(initial && Math.abs(pos - start) < 0.1)) {
          // Collapse repeated keyboard/slider seeks before requesting a new GOP.
          pendingSeek = window.setTimeout(() => {
            if (!buffered(el, pos)) begin(pos);
          }, 130);
        }
        initial = false;
      },
      { signal: life.signal },
    );
    el.addEventListener(
      'playing',
      () => {
        initial = false;
      },
      { signal: life.signal },
    );
    begin(start);
  };
  const life = new AbortController();
  mse.addEventListener('sourceopen', () => void init().catch(failed), {
    once: true,
    signal: life.signal,
  });
  el.src = src;
  return () => {
    disposed = true;
    life.abort();
    current?.abort();
    input.dispose();
    URL.revokeObjectURL(src);
    if (el.getAttribute('src') === src) {
      el.removeAttribute('src');
      el.load();
    }
  };
}
