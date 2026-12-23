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
const defaultTrack = computed(() => Math.max(0, source.value.audio?.findIndex((t) => t.default) ?? 0));
const soundtrack = computed(() => source.value.audio?.[defaultTrack.value]);
const dolby = computed(() => /^(eac3|ac3)$/i.test(soundtrack.value?.codec || ''));
const output = ref<'auto' | 'native' | 'local'>('auto');
const local = computed(() => {
  if (!dolby.value || output.value === 'native') return false;
  if (output.value === 'local') return true;
  const codec = soundtrack.value?.codec?.toLowerCase() === 'ac3' ? 'ac-3' : 'ec-3';
  return !document.createElement('audio').canPlayType('audio/mp4; codecs="' + codec + '"');
});
const localIssue = ref('');
const buffering = ref(false);
let waitTimer = 0;
function waitForMedia() {
  if (!local.value || buffering.value) return;
  clearTimeout(waitTimer);
  waitTimer = window.setTimeout(() => (buffering.value = true), 500);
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
    dolby.value &&
    !local.value &&
    !v.seeking &&
    !v.paused &&
    v.currentTime >= checkAudioAt &&
    v.webkitAudioDecodedByteCount === 0 &&
    !v.muted &&
    v.volume > 0
  ) {
    setOutput('local');
  }
}
let dispose: (() => void) | undefined;
function localFailed(error: unknown) {
  console.warn('Local audio playback failed', error);
  localIssue.value =
    '本机音轨处理失败，已恢复原始直放。若仍无声，请在播放设置中重试或使用 Jellyfin 客户端。';
  output.value = 'native';
  startAt = video.value?.currentTime || startAt;
  controls();
}
watch(
  video,
  async (v, _, onCleanup) => {
    ready();
    if (!v || !local.value) return;
    waitForMedia();
    let canceled = false;
    onCleanup(() => {
      canceled = true;
      dispose?.();
      dispose = undefined;
    });
    try {
      const { playDolby } = await import('./dolby');
      if (!canceled)
        dispose = playDolby(v, file.value, defaultTrack.value, startAt, item.duration, localFailed);
    } catch (err) {
      if (!canceled) localFailed(err);
    }
  },
  { flush: 'post' },
);
function setOutput(value: 'native' | 'local' | 'auto') {
  startAt = video.value?.currentTime ?? startAt;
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
      if (v.error) failed();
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
  if (local.value) {
    localFailed(video.value?.error?.message);
    return;
  }
  problem.value =
    '当前浏览器无法播放这个版本。请检查网络、尝试其他版本或使用兼容客户端。服务器不会自动转码。';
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
      v.muted = !v.muted;
      break;
    case 'arrowup':
      v.volume = Math.min(1, v.volume + 0.05);
      break;
    case 'arrowdown':
      v.volume = Math.max(0, v.volume - 0.05);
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
function changeAudio(n: number) {
  const list = audioTracks();
  if (list) Array.from(list).forEach((a, i) => (a.enabled = i === n));
}
let startAt = item.position;
function setup() {
  const v = video.value!;
  duration.value = v.duration;
  checkAudioAt = startAt + 2;
  seek(startAt);
  v.playbackRate = speed.value;
  v.volume = volume.value;
  v.muted = muted.value;
  audio.value = Array.from(audioTracks() || []).map(
    (t, i) => t.label || t.language || '音轨 ' + (i + 1),
  );
  const sub =
    captions.value === 0
      ? undefined
      : captions.value === 2
        ? source.value.subs[0]
        : source.value.subs.find((t) => /简体|简中|中文|chi|zho|chs/i.test(t.title));
  subtitle.value = sub ? String(sub.index) : '';
  setSub();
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
onMounted(() => {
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
        :key="source.id + String(local)"
        ref="video"
        :src="local ? undefined : file"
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
        ><small>{{ local ? '原画 · 本机立体声' : '原画直放' }}</small>
      </div>
      <p v-if="problem || localIssue || msg" class="video-error" role="alert">
        {{ problem || localIssue || msg }}
      </p>
      <p v-else-if="buffering && local && !settings" class="media-wait" role="status">
        正在缓冲原画与本机音轨…
      </p>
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
        <label v-if="dolby"
          >声音输出
          <select
            aria-label="声音输出"
            :value="output"
            @change="
              setOutput(($event.target as HTMLSelectElement).value as 'auto' | 'local' | 'native')
            "
          >
            <option value="auto">自动{{ local ? ' · 本机立体声' : ' · 原始音轨' }}</option>
            <option value="local">本机解码 · 立体声</option>
            <option value="native">原始音轨直放</option>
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
        <label v-if="!local && audio.length > 1"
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
          <button aria-label="静音" @click="video!.muted = !muted">
            <VolumeX v-if="muted" /><Volume2 v-else />
          </button>
          <input
            class="vol"
            type="range"
            aria-label="音量"
            min="0"
            max="1"
            step=".01"
            :value="volume"
            @input="video!.volume = Number(($event.target as HTMLInputElement).value)"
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
