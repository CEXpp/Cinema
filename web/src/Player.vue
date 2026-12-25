<script setup lang="ts">
import { onMounted, onBeforeUnmount, ref, computed, watch } from 'vue';
import {
  ArrowLeft,
  Play,
  Pause,
  Volume2,
  VolumeX,
  Maximize,
  PictureInPicture2,
  Settings2,
  RotateCcw,
  RotateCw,
} from 'lucide-vue-next';
import { defaultSpeed, skip, subsize, speeds, captions } from './preferences';
import { PlaybackMeter, TARGET, ahead, megabytesPerSecond } from './preload';
import { decodeText, toVtt } from './subtitles';
import { api, clock, size, title, type Playback } from './api';
const props = defineProps<{ playback: Playback }>();
const close = defineEmits<{ exit: [] }>();
const { item, sid, sources } = props.playback;
const video = ref<HTMLVideoElement>(),
  root = ref<HTMLDialogElement>();
const current = ref(item.position),
  duration = ref(item.duration),
  playing = ref(false),
  seeking = ref(false),
  settings = ref(false),
  visible = ref(true),
  problem = ref(''),
  msg = ref('');
const sourceIndex = ref(0),
  source = computed(() => sources[sourceIndex.value]!);
const file = computed(() => '/api/file/' + item.id + '/' + source.value.id);
const tracks = computed(() => source.value.audio ?? []);
const defaultTrack = computed(() =>
  Math.max(
    0,
    tracks.value.findIndex((t) => t.default),
  ),
);
const chosenTrack = ref<number>();
const trackIndex = computed(() => chosenTrack.value ?? defaultTrack.value);
const soundtrack = computed(() => tracks.value[trackIndex.value]);
type OutputMode = 'auto' | 'native' | 'local' | 'video';
const output = ref<OutputMode>('auto');
const fallback = ref(false);
const converted = ref(false);
const retryVideo = ref(false);
const processVideo = computed(() => output.value === 'video' || retryVideo.value);
const local = computed(() => {
  if (output.value === 'native') return false;
  if (
    output.value !== 'auto' ||
    fallback.value ||
    chosenTrack.value !== undefined ||
    defaultTrack.value > 0
  )
    return true;
  const codec = soundtrack.value?.codec?.toLowerCase() || '';
  if (/^(ac3|eac3)$/.test(codec)) {
    const mp4 = codec === 'ac3' ? 'ac-3' : 'ec-3';
    if (!document.createElement('audio').canPlayType('audio/mp4; codecs="' + mp4 + '"')) return true;
  }
  return (
    /^(dts|dca|truehd|mlp|pcm_)/.test(codec) ||
    /^(mpegts|ts|m2ts)(,|$)/i.test(source.value.container) ||
    /^prores/i.test(source.value.codec)
  );
});
// Preserve the original audio and video when both codecs can be passed through.
// Explicit original-file mode and unsupported devices stay browser-managed.
const original = ref(false);
const managed = computed(
  () =>
    local.value ||
    (output.value === 'auto' &&
      !original.value &&
      !!window.MediaSource &&
      /^(h264|hevc|vp9|av1)$/i.test(source.value.codec) &&
      /^(mp4|m4v|mov|mkv|webm)(,|$)/i.test(source.value.container) &&
      /^(aac|opus|eac3|ac3|mp3|flac)$/i.test(soundtrack.value?.codec || '')),
);
const bitrate = computed(() =>
  source.value.size && item.duration > 0 ? (source.value.size * 8) / item.duration / 1e6 : 0,
);
let meter: PlaybackMeter | undefined;
const metrics = ref({ speed: 0, ready: 0, total: 0, limited: false, waiting: false });
function updateStats() {
  const el = video.value;
  if (!el || (!settings.value && !buffering.value)) return;
  const ready = ahead(el.buffered, el.currentTime);
  metrics.value = {
    speed: meter?.speed() ?? 0,
    ready,
    total: Math.min(TARGET, meter?.seconds(el) ?? ready),
    limited: !!meter?.queue?.limited,
    waiting: meter?.waiting() ?? false,
  };
}
watch(settings, updateStats);
const waitLabel = computed(() =>
  !managed.value
    ? '正在缓冲…'
    : metrics.value.waiting
      ? '正在读取原片…'
      : converted.value
        ? '正在本机处理画面…'
        : local.value
          ? '正在准备音轨…'
          : '正在准备播放…',
);
const engineKey = computed(() =>
  [source.value.id, managed.value, local.value, trackIndex.value, processVideo.value].join('/'),
);
const modeLabel = computed(() =>
  !local.value ? '原画直放' : converted.value ? '本机处理画面和声音' : '原画 · 本机立体声',
);
const localIssue = ref('');
const buffering = ref(false);
let waitTimer = 0;
function waitForMedia() {
  if (buffering.value) return;
  clearTimeout(waitTimer);
  waitTimer = window.setTimeout(() => {
    buffering.value = true;
    updateStats();
  }, 900);
}
function ready() {
  clearTimeout(waitTimer);
  buffering.value = false;
}
let checkAudioAt = 0;
function timeUpdate() {
  const v = video.value as (HTMLVideoElement & { webkitAudioDecodedByteCount?: number }) | undefined;
  if (!v || seeking.value) return;
  current.value = v.currentTime;
  // Container support can differ from canPlayType's MP4 probe. Decoded bytes
  // distinguish a dropped track from a silent scene or a user's mute choice.
  if (
    output.value === 'auto' &&
    tracks.value.length > 0 &&
    !local.value &&
    !v.seeking &&
    !v.paused &&
    v.currentTime >= checkAudioAt &&
    (v.webkitAudioDecodedByteCount === 0 ||
      audioTracks()?.length === 0 ||
      (!v.videoWidth && !!source.value.codec)) &&
    !v.muted &&
    v.volume > 0
  ) {
    rememberPosition();
    fallback.value = true;
  }
}
let dispose: (() => void) | undefined;
let resume = true;
let initialized = false;
function rememberPosition() {
  const v = video.value;
  if (!v || v.readyState < 1) return;
  if (Number.isFinite(v.currentTime)) startAt = v.currentTime;
  if (!v.error) resume = !v.paused;
}
const attempted = new Set<number>();
function localFailed(error: unknown) {
  if (!local.value) return;
  console.warn('Local playback failed', error instanceof Error ? error.name : 'media');
  rememberPosition();
  const codec = [source.value.codec, soundtrack.value?.codec].filter(Boolean).join(' / ').toUpperCase();
  if (output.value === 'auto' && !retryVideo.value) {
    attempted.add(trackIndex.value);
    const other = tracks.value.findIndex(
      (t, i) =>
        !attempted.has(i) && /^(aac|ac3|eac3|mp3|opus|vorbis|flac|dts|truehd|pcm_)/i.test(t.codec || ''),
    );
    if (other >= 0) {
      chosenTrack.value = other;
      localIssue.value = '音轨处理失败，已切换到第 ' + (other + 1) + ' 条音轨。';
      controls();
      return;
    }
  }
  if (output.value === 'video' && source.value.codec?.toLowerCase() !== 'prores') {
    output.value = 'local';
    localIssue.value = '本机画面转换失败，已尝试保留原画并仅处理音轨。';
    controls();
    return;
  }
  localIssue.value =
    codec + ' 本机处理失败，已尝试原始直放。若无声，请切换音轨或用兼容的 Jellyfin 客户端。';
  chosenTrack.value = undefined;
  retryVideo.value = false;
  output.value = 'native';
  controls();
}
watch(
  video,
  async (v, _, onCleanup) => {
    ready();
    converted.value = false;
    meter = undefined;
    if (!v || !managed.value) {
      updateStats();
      return;
    }
    const session = (meter = new PlaybackMeter(bitrate.value));
    const direct = !local.value;
    const fail = (err: unknown) => {
      if (canceled || v !== video.value) return;
      if (direct) {
        rememberPosition();
        original.value = true;
      } else localFailed(err);
    };
    waitForMedia();
    let canceled = false;
    onCleanup(() => {
      canceled = true;
      dispose?.();
      dispose = undefined;
    });
    try {
      const { playLocal } = await import('./dolby');
      if (!canceled)
        dispose = playLocal(
          v,
          file.value,
          trackIndex.value,
          startAt,
          item.duration,
          processVideo.value,
          direct,
          session,
          (mode) => (converted.value = mode !== 'copy'),
          fail,
        );
    } catch (err) {
      fail(err);
    }
  },
  { flush: 'post' },
);
function setOutput(value: OutputMode) {
  original.value = false;
  retryVideo.value = false;
  attempted.clear();
  rememberPosition();
  if (value === 'native') chosenTrack.value = undefined;
  fallback.value = false;
  output.value = value;
  localIssue.value = '';
  problem.value = '';
}
const volume = ref(1),
  muted = ref(false),
  speed = ref(defaultSpeed.value),
  subtitle = ref(''),
  track = ref('');
watch(subsize, setLines);
const pip = !!document.pictureInPictureEnabled;
type AudioList = Array<{ enabled: boolean; label: string; language: string }>;
const audio = ref<string[]>([]);
let started = false,
  ending = false,
  hide = 0,
  timer = 0,
  generation = 0,
  epoch = 0;
let sequence = Promise.resolve();
function notify(event: 'start' | 'progress' | 'stop') {
  const v = video.value;
  if (!started || !v || ending) return sequence;
  const version = epoch;
  const body = { event, sid, source: source.value.id, position: v.currentTime, paused: v.paused };
  sequence = sequence.then(async () => {
    if (version !== epoch && event === 'progress') return;
    try {
      await api('events/' + item.id, body, 'POST', true);
      if (msg.value === '进度暂未同步') msg.value = '';
    } catch {
      msg.value = '进度暂未同步';
    }
  });
  return sequence;
}
function toggle() {
  const v = video.value;
  if (v?.paused)
    v.play().catch(() => {
      if (v.error && video.value === v) failed();
    });
  else v?.pause();
}
function seek(t: number) {
  const v = video.value;
  if (v && v.readyState >= 1) v.currentTime = Math.max(0, Math.min(t, duration.value));
}
function controls() {
  visible.value = true;
  clearTimeout(hide);
  hide = window.setTimeout(() => {
    if (playing.value && !settings.value && !seeking.value) visible.value = false;
  }, 2800);
}
function active() {
  ready();
  playing.value = true;
  problem.value = '';
  controls();
  if (!started) {
    started = true;
    notify('start');
  } else notify('progress');
}
function paused() {
  playing.value = false;
  controls();
  notify('progress');
}
function failed() {
  if (managed.value && !local.value) {
    rememberPosition();
    original.value = true;
    return;
  }
  if (local.value) {
    if (
      output.value === 'auto' &&
      !converted.value &&
      !retryVideo.value &&
      [3, 4].includes(video.value?.error?.code ?? 0)
    ) {
      rememberPosition();
      retryVideo.value = true;
      return;
    }
    localFailed(video.value?.error?.message);
    return;
  }
  if (output.value === 'auto' && [3, 4].includes(video.value?.error?.code ?? 0)) {
    rememberPosition();
    fallback.value = true;
    return;
  }
  ready();
  controls();
  problem.value =
    video.value?.error?.code === 2
      ? '读取失败，请检查网络。'
      : '无法播放 ' +
        [source.value.container?.split(',')[0], source.value.codec, soundtrack.value?.codec]
          .filter(Boolean)
          .join(' / ')
          .toUpperCase() +
        '。请换版本，或用 Findroid 的 mpv 等兼容播放器。';
}
function full() {
  if (document.fullscreenElement) document.exitFullscreen();
  else
    root.value
      ?.querySelector('.screen')
      ?.requestFullscreen()
      .catch(() => (msg.value = '此设备不支持全屏'));
}
function key(e: KeyboardEvent) {
  if (
    e.target instanceof HTMLInputElement ||
    e.target instanceof HTMLSelectElement ||
    e.ctrlKey ||
    e.metaKey ||
    e.altKey
  )
    return;
  const v = video.value;
  if (!v) return;
  if (e.key === ' ' && e.target instanceof HTMLButtonElement && e.target.matches(':focus-visible'))
    return;
  switch (e.key.toLowerCase()) {
    case 'escape':
      if (settings.value) settings.value = false;
      else exit();
      break;
    case ' ':
    case 'k':
      toggle();
      break;
    case 'home':
      seek(0);
      break;
    case 'arrowright':
      seek(v.currentTime + skip.value);
      break;
    case 'arrowleft':
      seek(v.currentTime - skip.value);
      break;
    case 'f':
      full();
      break;
    case 'm':
      toggleMute(v);
      break;
    case 'arrowup':
      setVolume(v, v.volume + 0.05);
      break;
    case 'arrowdown':
      setVolume(v, v.volume - 0.05);
      break;
    default:
      return;
  }
  controls();
  e.preventDefault();
}
function setLines() {
  const cueList = video.value?.textTracks[0]?.activeCues;
  if (!cueList) return;
  for (let i = 0; i < cueList.length; i++) {
    const cue = cueList[i];
    if (cue instanceof VTTCue) {
      cue.snapToLines = false;
      cue.line = visible.value
        ? Math.max(35, Math.min(80, 95 - 12500 / (video.value?.clientHeight || 600)))
        : 92;
      cue.lineAlign = 'end';
    }
  }
}
watch(visible, setLines);
const delay = ref(0);
let captionText = '';
function failedSub() {
  msg.value = '无法读取字幕，请尝试 SRT、VTT、ASS 或 SSA 文本文件';
}
function renderSub() {
  if (!captionText) return;
  try {
    const text = toVtt(captionText, delay.value);
    if (track.value) URL.revokeObjectURL(track.value);
    track.value = URL.createObjectURL(new Blob([text], { type: 'text/vtt' }));
    msg.value = '';
  } catch {
    failedSub();
  }
}
async function setSub(file?: File) {
  const ver = ++generation;
  if (track.value) URL.revokeObjectURL(track.value);
  track.value = '';
  captionText = '';
  delay.value = 0;
  msg.value = '';
  if (!file && subtitle.value === '') return;
  try {
    let bytes: ArrayBuffer;
    if (file) {
      if (file.size > 4000000) throw Error();
      bytes = await file.arrayBuffer();
    } else {
      const res = await fetch('/api/sub/' + item.id + '/' + source.value.id + '/' + subtitle.value);
      if (!res.ok) throw Error();
      bytes = await res.arrayBuffer();
    }
    if (ver !== generation) return;
    captionText = decodeText(bytes);
    renderSub();
  } catch {
    if (ver === generation) failedSub();
  }
}
function chooseFile(e: Event) {
  const file = (e.target as HTMLInputElement).files?.[0];
  if (file) {
    (e.target as HTMLInputElement).value = '';
    subtitle.value = 'local';
    setSub(file);
  }
}
function audioTracks() {
  return (video.value as (HTMLVideoElement & { audioTracks?: AudioList }) | undefined)?.audioTracks;
}
function toggleMute(v: HTMLVideoElement) {
  if (!v.volume) {
    v.volume = 0.5;
    v.muted = false;
  } else v.muted = !v.muted;
}
function setVolume(v: HTMLVideoElement, value: number) {
  v.volume = Math.max(0, Math.min(1, value));
  if (value > 0) v.muted = false;
}
function changeAudio(n: number) {
  if (tracks.value.length > 1) {
    setOutput(output.value === 'native' ? 'auto' : output.value);
    chosenTrack.value = n;
    return;
  }
  const list = audioTracks();
  if (list) Array.from(list).forEach((a, i) => (a.enabled = i === n));
}
let startAt = item.position;
function setup() {
  const v = video.value!;
  duration.value = Number.isFinite(v.duration) ? v.duration : item.duration;
  checkAudioAt = startAt + 2;
  seek(startAt);
  v.playbackRate = speed.value;
  v.volume = volume.value;
  v.muted = muted.value;
  audio.value = Array.from(audioTracks() || []).map(
    (t, i) => t.label || t.language || '音轨 ' + (i + 1),
  );
  if (!initialized) {
    initialized = true;
    const sub =
      captions.value === 0
        ? undefined
        : captions.value === 2
          ? source.value.subs[0]
          : source.value.subs.find((t) => /简体|简中|中文|chi|zho|chs/i.test(t.title));
    subtitle.value = sub ? String(sub.index) : '';
    setSub();
  }
  if (!resume) {
    ready();
    controls();
    return;
  }
  v.play().catch(() => {
    ready();
    controls();
  });
}
async function switchSource(n: number) {
  if (n === sourceIndex.value) return;
  startAt = video.value?.currentTime || 0;
  video.value?.pause();
  await notify('stop');
  epoch++;
  started = false;
  problem.value = '';
  output.value = 'auto';
  localIssue.value = '';
  initialized = false;
  original.value = false;
  retryVideo.value = false;
  attempted.clear();
  resume = true;
  fallback.value = false;
  chosenTrack.value = undefined;
  sourceIndex.value = n;
}
function background() {
  if (document.hidden) notify('progress');
}
function unload() {
  notify('stop');
}
async function exit() {
  if (ending) return;
  video.value?.pause();
  // Skip any queued progress snapshots. The stop event contains the final position.
  epoch++;
  const done = notify('stop');
  ending = true;
  if (document.fullscreenElement) await document.exitFullscreen().catch(() => {});
  await Promise.race([done, new Promise((r) => setTimeout(r, 4000))]);
  close('exit');
}
let statsTimer = 0;
onMounted(() => {
  statsTimer = window.setInterval(updateStats, 750);
  root.value?.showModal();
  root.value?.focus();
  window.addEventListener('keydown', key);
  window.addEventListener('resize', setLines);
  document.addEventListener('visibilitychange', background);
  window.addEventListener('pagehide', unload);
  timer = window.setInterval(() => {
    if (playing.value) notify('progress');
  }, 10000);
});
onBeforeUnmount(() => {
  ready();
  clearInterval(timer);
  clearInterval(statsTimer);
  clearTimeout(hide);
  generation++;
  window.removeEventListener('keydown', key);
  window.removeEventListener('resize', setLines);
  document.removeEventListener('visibilitychange', background);
  window.removeEventListener('pagehide', unload);
  if (track.value) URL.revokeObjectURL(track.value);
});
</script>

<template>
  <dialog
    ref="root"
    tabindex="-1"
    class="player"
    :class="{ hiddenControls: !visible }"
    @pointermove="controls"
    @touchstart="controls"
    @focusin="controls"
    @cancel.prevent="exit"
    :style="{ '--subsize': subsize + '%' }"
    aria-label="原画播放器"
  >
    <div class="screen" style="width: 100%; height: 100%; background: #000">
      <video
        :key="engineKey"
        ref="video"
        :src="managed ? undefined : file"
        playsinline
        preload="auto"
        @loadedmetadata="setup"
        @timeupdate="timeUpdate"
        @waiting="waitForMedia"
        @seeking="waitForMedia"
        @canplay="ready"
        @playing="active"
        @pause="paused"
        @seeked="
          checkAudioAt = video!.currentTime + 2;
          notify('progress');
        "
        @ended="exit"
        @error="failed"
        @volumechange="
          volume = video!.volume;
          muted = video!.muted;
        "
        @click="toggle"
        @dblclick="full"
      >
        <track
          v-if="track"
          :key="track"
          :src="track"
          kind="subtitles"
          label="字幕"
          default
          @load="setLines"
          @cuechange="setLines"
          @error="failedSub"
        />
      </video>
      <div class="control-top">
        <button aria-label="返回片库" @click="exit"><ArrowLeft /></button
        ><strong>{{ title(item) }}</strong
        ><small>{{ modeLabel }}</small>
      </div>
      <p v-if="problem || localIssue || msg" class="video-error" role="alert">
        {{ problem || localIssue || msg }}
      </p>
      <p v-else-if="buffering && !settings" class="media-wait" role="status">{{ waitLabel }}</p>
      <button
        v-if="!playing && !problem && !settings && !buffering"
        class="center-play"
        aria-label="开始播放"
        @click="toggle"
      >
        <Play fill="currentColor" />
      </button>
      <div v-if="settings" class="settings">
        <strong>播放设置</strong>
        <p>
          {{
            source.container?.split(',').includes('mp4')
              ? 'MP4'
              : source.container?.split(',')[0]?.toUpperCase()
          }}
          · {{ source.codec?.toUpperCase() }} · {{ source.height }}p · {{ size(source.size) }}
          <template v-if="soundtrack?.codec">
            · {{ soundtrack.codec.toUpperCase() }} {{ soundtrack.channels === 6 ? '5.1' : '' }}</template
          >
        </p>
        <section class="stream-stats" aria-label="播放状态">
          <dl>
            <div>
              <dt>接收网速</dt>
              <dd>
                {{ managed ? megabytesPerSecond(metrics.speed).toFixed(2) : '—' }}
                <small v-if="managed"> MB/s</small>
              </dd>
            </div>
            <div>
              <dt>{{ speed }}× 预计所需</dt>
              <dd>
                {{ bitrate ? megabytesPerSecond(bitrate, speed).toFixed(2) : '—' }}
                <small v-if="bitrate"> MB/s</small>
              </dd>
            </div>
            <div>
              <dt>平均码率</dt>
              <dd>{{ bitrate ? bitrate.toFixed(1) : '—' }}<small v-if="bitrate"> Mbps</small></dd>
            </div>
            <div>
              <dt>剩余缓冲</dt>
              <dd>{{ clock(metrics.total / speed) }}</dd>
            </div>
          </dl>
          <progress v-if="managed" :max="TARGET" :value="metrics.total" aria-label="预载进度"></progress>
          <span v-if="managed"
            >已预载 {{ clock(metrics.total) }} · 可立即播放 {{ clock(metrics.ready)
            }}{{ metrics.limited ? ' · 设备保护' : ' · 目标 05:00' }}</span
          >
          <span v-else>浏览器管理缓冲，未提供实时网速</span>
        </section>
        <label v-if="tracks.length || local || localIssue"
          >声音输出
          <select
            aria-label="声音输出"
            :value="output"
            @change="setOutput(($event.target as HTMLSelectElement).value as OutputMode)"
          >
            <option value="auto">自动 · {{ modeLabel }}</option>
            <option value="local">本机解码 · 立体声</option>
            <option value="video">本机处理画面和声音</option>
            <option value="native">原始直放 · 默认音轨</option>
          </select>
        </label>
        <label v-if="sources.length > 1"
          >影片版本<select
            :value="sourceIndex"
            @change="switchSource(Number(($event.target as HTMLSelectElement).value))"
          >
            <option v-for="(v, n) in sources" :key="v.id" :value="n">
              {{ v.name || v.height + 'p' }}
            </option>
          </select></label
        >
        <label v-if="tracks.length > 1"
          >音轨<select
            aria-label="音轨"
            :value="trackIndex"
            @change="changeAudio(Number(($event.target as HTMLSelectElement).value))"
          >
            <option v-for="(a, i) in tracks" :key="i" :value="i">
              {{ i + 1 }} ·
              {{
                a.label ||
                [a.language, a.codec?.toUpperCase(), a.channels ? a.channels + ' 声道' : '']
                  .filter(Boolean)
                  .join(' · ') ||
                '音轨'
              }}{{ a.default ? ' · 默认' : '' }}
            </option>
          </select></label
        >
        <label v-else-if="!local && audio.length > 1"
          >音轨<select @change="changeAudio(Number(($event.target as HTMLSelectElement).value))">
            <option v-for="(a, n) in audio" :key="n" :value="n">{{ a }}</option>
          </select></label
        >
        <label
          >字幕<select v-model="subtitle" @change="setSub()">
            <option value="">关闭</option>
            <option v-if="subtitle === 'local'" value="local">本机字幕</option>
            <option v-for="t in source.subs" :key="t.index" :value="String(t.index)">
              {{ t.title }}
            </option>
          </select></label
        >
        <label>本机字幕<input type="file" accept=".srt,.vtt,.ass,.ssa" @change="chooseFile" /></label>
        <div v-if="subtitle" class="sub-sync">
          <span>字幕时间 {{ delay > 0 ? '+' : '' }}{{ delay.toFixed(1) }} 秒</span>
          <div>
            <button
              @click="
                delay = Math.max(-60, delay - 0.5);
                renderSub();
              "
            >
              提前 0.5 秒</button
            ><button
              @click="
                delay = 0;
                renderSub();
              "
            >
              复位</button
            ><button
              @click="
                delay = Math.min(60, delay + 0.5);
                renderSub();
              "
            >
              延后 0.5 秒
            </button>
          </div>
        </div>
        <label
          >字幕大小 {{ subsize }}%<input
            aria-label="字幕大小"
            type="range"
            min="70"
            max="175"
            step="5"
            v-model.number="subsize"
        /></label>
        <label
          >播放速度<select v-model.number="speed" @change="video!.playbackRate = speed">
            <option v-for="x in speeds" :key="x" :value="x">{{ x }} ×</option>
          </select></label
        >
      </div>
      <div class="controls">
        <input
          aria-label="播放进度"
          type="range"
          :max="duration || 0"
          min="0"
          step="0.1"
          v-model.number="current"
          @input="seeking = true"
          @change="
            seeking = false;
            seek(current);
          "
          @pointercancel="seeking = false"
        />
        <div class="tools">
          <button :aria-label="playing ? '暂停' : '播放'" @click="toggle">
            <Pause v-if="playing" /><Play v-else fill="currentColor" />
          </button>
          <button :aria-label="'快退' + skip + '秒'" @click="seek(current - skip)"><RotateCcw /></button>
          <button :aria-label="'快进' + skip + '秒'" @click="seek(current + skip)"><RotateCw /></button>
          <span>{{ clock(current) }} / {{ clock(duration) }}</span>
          <button aria-label="静音" @click="toggleMute(video!)">
            <VolumeX v-if="muted || !volume" /><Volume2 v-else />
          </button>
          <input
            class="vol"
            type="range"
            aria-label="音量"
            min="0"
            max="1"
            step=".01"
            :value="volume"
            @input="setVolume(video!, Number(($event.target as HTMLInputElement).value))"
          />
          <button
            v-if="pip"
            aria-label="画中画"
            @click="video?.requestPictureInPicture().catch(() => (msg = '暂不支持画中画'))"
          >
            <PictureInPicture2 />
          </button>
          <button aria-label="播放设置" :aria-expanded="settings" @click="settings = !settings">
            <Settings2 />
          </button>
          <button aria-label="全屏" @click="full"><Maximize /></button>
        </div>
      </div>
    </div>
  </dialog>
</template>
<style scoped>
.stream-stats {
  border-block: 1px solid #ffffff18;
  padding: 12px 0;
  color: #bdc8cd;
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}
.stream-stats dl {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  margin: 0;
  gap: 12px;
}
.stream-stats dd {
  margin: 4px 0 0;
  font-size: 15px;
  color: white;
  white-space: nowrap;
}
.stream-stats small {
  font-size: 11px;
  color: #c5d1d4;
}
.stream-stats progress {
  display: block;
  width: 100%;
  height: 4px;
  accent-color: #aed9e9;
  margin: 10px 0 6px;
  border: 0;
  border-radius: 6px;
  overflow: hidden;
}
.stream-stats progress::-webkit-progress-bar {
  background: #ffffff21;
}
.stream-stats progress::-webkit-progress-value {
  background: #aed9e9;
}
.stream-stats span {
  display: block;
  margin-top: 6px;
  line-height: 1.5;
}

.media-wait {
  position: absolute;
  left: 50%;
  top: 50%;
  transform: translate(-50%, -50%);
  padding: 10px 19px;
  border-radius: 24px;
  background: #0c151dcc;
  box-shadow: var(--rim);
  backdrop-filter: blur(16px);
  color: white;
  pointer-events: none;
  white-space: nowrap;
}
</style>
