// One authenticated input for both tracks. Copy the video whenever MSE
// accepts it. Re-encode on this device only as a last resort.
import {
  AudioSampleSink,
  AudioSampleSource,
  EncodedPacketSink,
  EncodedAudioPacketSource,
  EncodedPacket,
  EncodedVideoPacketSource,
  Input,
  MATROSKA,
  MP4,
  MPEG_TS,
  QTFF,
  WEBM,
  VideoSampleSink,
  VideoSampleSource,
  VideoSample,
  canEncodeVideo,
  QUALITY_HIGH,
  Mp4OutputFormat,
  NullTarget,
  Output,
  UrlSource,
  canEncodeAudio,
  type InputAudioTrack,
  type InputVideoTrack,
} from 'mediabunny';
import { SegmentQueue, clearWindow, deviceLimits, type PlaybackMeter } from './preload';
type PictureMode = 'copy' | 'avc' | 'vp9';

async function prepareAudio(track: InputAudioTrack) {
  const codec = await track.getCodec();
  if (codec === 'ac3' || codec === 'eac3') {
    Reflect.set(globalThis, Symbol.for('@mediabunny/ac3:workerUrl'), '/assets/dolby.worker.js');
    (await import('@mediabunny/ac3')).registerAc3Decoder();
  } else if (codec === 'dts') {
    Reflect.set(globalThis, Symbol.for('@mediabunny/dts:workerUrl'), '/assets/dts.worker.js');
    (await import('@mediabunny/dts')).registerDtsDecoder();
  } else if (codec === 'truehd') {
    Reflect.set(globalThis, Symbol.for('@mediabunny/truehd:workerUrl'), '/assets/truehd.worker.js');
    (await import('@mediabunny/truehd')).registerTrueHdDecoder();
  }
  if (!codec || !(await track.canDecode())) throw Error('audio decoder unavailable');
}

async function preparePicture(
  video: InputVideoTrack,
  force: boolean,
  available: (codecs: string) => boolean,
) {
  const codec = await video.getCodec();
  const description = await video.getCodecParameterString();
  if (!force && description && codec !== 'prores' && available(description))
    return { mode: 'copy' as const, description };
  if (codec === 'hevc' && (force || !(await video.canDecode()))) {
    const { registerHevcDecoder } = await import('@hevcjs/mediabunny-plugin');
    await registerHevcDecoder({ workerUrl: '/assets/hevc/decode-worker.js', force: true });
  }
  if (codec === 'prores') {
    Reflect.set(globalThis, Symbol.for('turbores:workerUrl'), '/assets/prores.worker.js');
    (await import('@mediabunny/prores')).registerProresDecoder();
  }
  if (!codec || !(await video.canDecode())) throw Error('video decoder unavailable');
  const options = { width: await video.getCodedWidth(), height: await video.getCodedHeight() };
  for (const [mode, description] of [
    ['avc', 'avc1.42E01F'],
    ['vp9', 'vp09.00.41.08'],
  ] as const) {
    if (available(description) && (await canEncodeVideo(mode, options))) return { mode, description };
  }
  throw Error('video encoder unavailable');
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
  encoder: 'opus' | 'aac' | 'copy',
  meter: PlaybackMeter,
  fail: (error: unknown) => void,
  mode: PictureMode,
  origin: number,
  position: number,
  signal: AbortSignal,
) {
  const packets = new EncodedPacketSink(video);

  const key =
    (position > 0 ? await packets.getKeyPacket(position + origin) : null) ??
    (await packets.getFirstKeyPacket());
  const config = await video.getDecoderConfig();
  const codec = await video.getCodec();
  if (!key || (mode === 'copy' && !config) || !codec) throw Error('missing keyframe');
  signal.throwIfAborted();
  await clearWindow(buffer);
  signal.throwIfAborted();
  const base = Math.max(0, key.timestamp);
  buffer.timestampOffset = Math.max(0, base - origin);
  const pending: Uint8Array[] = [];
  let segmentStart = buffer.timestampOffset;
  let lastVideoTime = segmentStart;
  let emitted = false;
  let queue: SegmentQueue;
  const emit = (bytes: Uint8Array) => {
    pending.push(bytes);
  };
  const output = new Output({
    format: new Mp4OutputFormat({
      fastStart: 'fragmented',
      minimumFragmentDuration: 1,
      onFtyp: emit,
      onMoov: emit,
      onMoof: (data, _position, timestamp) => {
        segmentStart = buffer.timestampOffset + timestamp;
        emit(data);
      },
      onMdat: (data) => {
        emit(data);
        queue.push(segmentStart, lastVideoTime, pending.splice(0));
        emitted = true;
      },
    }),
    target: new NullTarget(),
  });
  const picture =
    mode === 'copy'
      ? new EncodedVideoPacketSource(codec)
      : new VideoSampleSource({
          codec: mode,
          bitrate: QUALITY_HIGH,
          keyFrameInterval: 1,
          latencyMode: 'realtime',
        });
  const audioCodec = await audio.getCodec();
  if (!audioCodec) throw Error('missing sound format');
  const audioConfig = encoder === 'copy' ? await audio.getDecoderConfig() : null;
  if (encoder === 'copy' && !audioConfig) throw Error('audio config unavailable');
  const sound =
    encoder === 'copy'
      ? new EncodedAudioPacketSource(audioCodec)
      : new AudioSampleSource({
          codec: encoder,
          bitrate: 192000,
          transform: { numberOfChannels: 2, sampleRate: 48000 },
        });
  output.addVideoTrack(picture);
  output.addAudioTrack(sound);
  const raw = encoder === 'copy' ? new EncodedPacketSink(audio) : null;
  const decoded = raw
    ? raw.packets((await raw.getPacket(base)) ?? undefined)
    : new AudioSampleSink(audio).samples(base);
  let firstAudio = true;
  // Some platform encoders accept only 8-bit 4:2:0 input. Normalize high-bit-depth and
  // 4:2:2 samples for compatibility output only. Never draw or modify copied video.
  let canvas: OffscreenCanvas | undefined;
  signal.throwIfAborted();
  queue = new SegmentQueue(el, buffer, meter, fail, mode !== 'copy');
  try {
    await output.start();
    let sample = await decoded.next();
    if (sample.done) throw Error('no audio');
    let first = true,
      audioClosed = false;
    try {
      const frames = mode === 'copy' ? packets.packets(key) : new VideoSampleSink(video).samples(base);
      for await (const packet of frames) {
        try {
          signal.throwIfAborted();
          lastVideoTime = Math.max(lastVideoTime, packet.timestamp - origin);
          while (!sample.done && sample.value.timestamp <= packet.timestamp + 0.1) {
            signal.throwIfAborted();
            const frame = sample.value;
            const timestamp = Math.max(0, frame.timestamp - base);
            if (frame instanceof EncodedPacket && sound instanceof EncodedAudioPacketSource) {
              await sound.add(
                frame.clone({ timestamp }),
                firstAudio ? { decoderConfig: audioConfig! } : undefined,
              );
              firstAudio = false;
            } else if (!(frame instanceof EncodedPacket) && sound instanceof AudioSampleSource) {
              frame.setTimestamp(timestamp);
              await sound.add(frame);
              frame.close();
            }
            sample = await decoded.next();
          }
          if (sample.done && !audioClosed) {
            sound.close();
            audioClosed = true;
          }
          if (packet instanceof VideoSample && picture instanceof VideoSampleSource) {
            const timestamp = Math.max(0, packet.timestamp - base);
            if (packet.format === 'I420' || packet.format === 'NV12') {
              packet.setTimestamp(timestamp);
              await picture.add(packet, { keyFrame: first });
            } else {
              canvas ??= new OffscreenCanvas(packet.displayWidth, packet.displayHeight);
              const ctx = canvas.getContext('2d', { alpha: false });
              if (!ctx) throw Error('video conversion unavailable');
              packet.draw(ctx, 0, 0);
              const frame = new VideoSample(canvas, { timestamp, duration: packet.duration });
              try {
                await picture.add(frame, { keyFrame: first });
              } finally {
                frame.close();
              }
            }
          } else if (!(packet instanceof VideoSample) && picture instanceof EncodedVideoPacketSource)
            await picture.add(
              packet.clone({ timestamp: Math.max(0, packet.timestamp - base) }),
              first ? { decoderConfig: config! } : undefined,
            );
          first = false;
          if (emitted) {
            emitted = false;
            await queue.throttle(signal);
          }
        } finally {
          if (packet instanceof VideoSample) packet.close();
        }
      }
    } finally {
      if (!sample.done && !(sample.value instanceof EncodedPacket)) sample.value.close();
    }
    signal.throwIfAborted();
    await output.finalize();
    await queue.drain(signal);
  } finally {
    await queue.close();
    await decoded.return();
    if (output.state === 'started') await output.cancel();
  }
}

export function playLocal(
  el: HTMLVideoElement,
  url: string,
  track: number,
  start: number,
  length: number,
  forceVideo: boolean,
  passthrough: boolean,
  meter: PlaybackMeter,
  onMode: (mode: PictureMode) => void,
  onError: (error: unknown) => void,
) {
  const engine =
    window.MediaSource ??
    (window as Window & { ManagedMediaSource?: typeof MediaSource }).ManagedMediaSource;
  if (!engine) throw Error('no media source');
  if (!window.MediaSource) el.disableRemotePlayback = true;
  const mse = new engine();
  const src = URL.createObjectURL(mse);
  const source = new UrlSource(url, {
    maxCacheSize: deviceLimits().inputCache,
    parallelism: 2,
    getRetryDelay: (n) => (n < 3 ? 0.5 * (n + 1) : null),
  });
  source.on('read', ({ start, end }) => meter.receive(end - start));
  const input = new Input({
    formats: [MATROSKA, MP4, WEBM, QTFF, MPEG_TS],
    source,
  });
  let disposed = false;
  let current: AbortController | undefined;
  let chain = Promise.resolve();
  let reported = false;
  const failed = (err: unknown) => {
    if (!disposed && !reported) {
      reported = true;
      onError(err);
    }
  };
  const init = async () => {
    const video = await input.getPrimaryVideoTrack();
    const audio = (await input.getAudioTracks())[track];
    if (!video || !audio) throw Error('track unavailable');
    if (!passthrough) await prepareAudio(audio);
    const origin = Math.max(0, await video.getFirstTimestamp());
    const declared = await input.getDurationFromMetadata();
    const duration = declared && Number.isFinite(declared) && declared > 0 ? declared : length;
    const mime = (v: string, a: string) => 'video/mp4; codecs="' + v + ', ' + a + '"';
    const options = { numberOfChannels: 2, sampleRate: 48000, bitrate: 192000 };
    const direct = passthrough ? await audio.getCodecParameterString() : null;
    if (passthrough && !direct) throw Error('native audio required');
    const canOpus = !direct && (await canEncodeAudio('opus', options));
    const accepts = (v: string) =>
      direct
        ? engine.isTypeSupported(mime(v, direct))
        : (canOpus && engine.isTypeSupported(mime(v, 'opus'))) ||
          engine.isTypeSupported(mime(v, 'mp4a.40.2'));
    if (passthrough && !accepts((await video.getCodecParameterString()) ?? ''))
      throw Error('original file required');
    const { mode, description } = await preparePicture(video, forceVideo, accepts);
    const opus = canOpus && engine.isTypeSupported(mime(description, 'opus'));
    if (!direct && !opus && !(await canEncodeAudio('aac', options))) {
      Reflect.set(globalThis, Symbol.for('@mediabunny/aac-encoder:workerUrl'), '/assets/aac.worker.js');
      (await import('@mediabunny/aac-encoder')).registerAacEncoder();
      if (!(await canEncodeAudio('aac', options))) throw Error('audio encoder unavailable');
    }
    if (disposed) return;
    onMode(mode);
    const buffer = mse.addSourceBuffer(mime(description, direct || (opus ? 'opus' : 'mp4a.40.2')));
    if (duration > 0) mse.duration = duration;
    const begin = (target: number) => {
      current?.abort();
      const controller = (current = new AbortController());
      chain = chain.then(async () => {
        if (controller.signal.aborted) return;
        try {
          await render(
            el,
            buffer,
            video,
            audio,
            direct ? 'copy' : opus ? 'opus' : 'aac',
            meter,
            (err) => {
              if (!controller.signal.aborted) {
                controller.abort();
                failed(err);
              }
            },
            mode,
            origin,
            target,
            controller.signal,
          );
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
        if (
          !buffered(el, pos) &&
          !meter.queue?.covers(pos) &&
          !(initial && Math.abs(pos - start) < 0.1)
        ) {
          // Collapse repeated keyboard/slider seeks before requesting a new GOP.
          pendingSeek = window.setTimeout(() => {
            if (!buffered(el, pos) && !meter.queue?.covers(pos)) begin(pos);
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
