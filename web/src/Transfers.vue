<script setup lang="ts">
import { ref, onMounted, onUnmounted } from 'vue';
import { api as request, errorText, size, clock } from './api';
import { ListVideo } from 'lucide-vue-next';
import Catalog from './Catalog.vue';
import Discovery from './Discovery.vue';
import VaultDiscovery from './VaultDiscovery.vue';
const props = defineProps<{ admin: boolean; initial: string; discovery?: 'vault' | 'discovery' }>();
function api<T>(path: string, body?: unknown) {
  // Each instance uses its own existing queue. Only discovery previews need a separate check.
  if (props.discovery && path === 'preview') return request<T>(props.discovery + '/preview', body);
  return request<T>(props.discovery === 'vault' && path !== 'scan' ? 'vault/' + path : path, body);
}
const emit = defineEmits<{ play: [id: string] }>();
type Limits = { down: number; up: number; peers: number };
const limits = ref<Limits>();
const saved = ref(false),
  mode = ref<'online' | 'catalog' | 'bt'>('online');
const records = ref<HTMLElement>();
function showRecords() {
  records.value?.scrollIntoView({ block: 'center', behavior: 'smooth' });
}
function order(source: string, name: string, library: string, expected: number) {
  action(async () => {
    const p = await api<Plan>('preview', { source });
    disk.value = p.disk;
    if (p.size > p.disk.available) throw Error('可用空间不足，请切换版本。');
    if (library === 'Series') {
      const tag = name.split(' ').at(-1)!.toUpperCase();
      const episodes = p.files.filter(([n]) => /\.(mp4|mkv|m4v|mov|webm|avi|ts|m2ts)$/i.test(n));
      const wrong = episodes.some(([n]) => {
        const match = n
          .split('/')
          .pop()
          ?.match(/\bS(\d{1,4})E(\d{1,4})\b/i);
        if (!match) return tag.includes('E') && episodes.length > 1;
        const s = 'S' + Number(match[1]).toString().padStart(2, '0');
        return tag !== (tag.includes('E') ? s + 'E' + Number(match[2]).toString().padStart(2, '0') : s);
      });
      if (wrong) throw Error('文件清单与选择的季集不符，未下载。请换一个版本。');
    }
    if (p.size !== expected) {
      preview.value = p;
      target.value = library;
      title.value = name;
      authorized.value = false;
      return;
    }
    await api('jobs', { preview: p.preview, title: name, target: library, authorized: true });
  });
}
async function applyLimits() {
  if (!limits.value) return;
  limits.value = await api<Limits>('limits', limits.value);
  saved.value = true;
}
function select(source: string, name: string) {
  action(async () => {
    reset();
    const plan = await api<Plan>('preview', { source });
    disk.value = plan.disk;
    preview.value = plan;
    title.value = [...name.replace(/[\\/:]/g, '-').replace(/^\.+/, '').trim()].slice(0, 60).join('');
    if (props.discovery) window.scrollTo(0, 0);
  });
}
type Disk = {
  free: number;
  total: number;
  reserve: number;
  reserved: number;
  available: number;
  used: number;
};
type Plan = { preview: string; size: number; files: [string, number][]; disk: Disk };
type Row = {
  position?: number;
  id: string;
  title: string;
  state: string;
  size: number;
  target: string;
  item?: string;
  progress?: { bytes: number; down: number; up: number };
};
const labels: Record<string, string> = {
  queued: '等待中',
  review: '实际文件超出预留，请核对大小后确认',
  running: '正在下载',
  stopping: '正在暂停',
  paused: '已暂停',
  error: '未完成，请检查空间、文件名和网络后重试',
  discarded: '已删除未完成文件',
  cancelled: '已取消，保留已有文件',
  removed: '影片已永久删除，可重新点片',
  imported: '文件已入库，等待媒体库索引',
  importing: '正在整理入库',
  unavailable: '文件已移出片库，请检查回收站',
};
const source = ref(''),
  file = ref<HTMLInputElement>(),
  error = ref(''),
  busy = ref(false),
  authorized = ref(false);
const preview = ref<Plan>(),
  disk = ref<Disk>(),
  jobs = ref<Row[]>([]),
  title = ref(''),
  target = ref('Movies');
let timer = 0,
  loading = false;
function reset() {
  preview.value = undefined;
  authorized.value = false;
  error.value = '';
}
async function refresh() {
  if (loading) return;
  loading = true;
  try {
    const data = await api<{ disk: Disk; jobs: Row[]; limits: Limits }>('jobs');
    disk.value = data.disk;
    jobs.value = data.jobs;
    limits.value ??= data.limits;
  } catch (e) {
    error.value = errorText(e);
  } finally {
    loading = false;
  }
}
onMounted(() => {
  refresh();
  timer = window.setInterval(() => {
    if (!document.hidden) refresh();
  }, 5000);
});
onUnmounted(() => clearInterval(timer));
async function action(task: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    await task();
    await refresh();
  } catch (e) {
    error.value = errorText(e);
  } finally {
    busy.value = false;
  }
}
async function inspect() {
  reset();
  const f = file.value?.files?.[0];
  let data = source.value.trim();
  if (f) {
    if (f.size > 2800000) throw Error('种子元数据不能超过 2.8 MB，影片大小只受可用空间限制。');
    const bytes = new Uint8Array(await f.arrayBuffer());
    let bin = '';
    for (let i = 0; i < bytes.length; i += 16384)
      bin += String.fromCharCode(...bytes.subarray(i, i + 16384));
    data = btoa(bin);
  } else if (!data.startsWith('magnet:')) throw Error('请粘贴磁力链接或选择种子文件');
  const plan = await api<Plan>('preview', { source: data });
  disk.value = plan.disk;
  preview.value = plan;
  const main = plan.files.find(([n]) => /\.(mp4|mkv|m4v|mov|webm|avi|ts|m2ts)$/i.test(n));
  title.value =
    main?.[0]
      .split('/')
      .pop()
      ?.replace(/\.[^.]+$/, '') || '';
}
async function confirm() {
  await api('jobs', {
    preview: preview.value?.preview,
    title: title.value,
    target: target.value,
    authorized: authorized.value,
  });
  reset();
  source.value = '';
  if (file.value) file.value.value = '';
}
function clearFiles(j: Row) {
  const confirm = window.prompt(
    '将永久删除未完成的文件，且无法继续下载。请输入任务名称确认。\n' + j.title,
  );
  if (confirm === null) return;
  action(async () => {
    if (confirm !== j.title) throw Error('名称不一致，未删除');
    await api('discard/' + j.id, { confirm });
  });
}
function command(j: Row, cmd: string) {
  action(async () => {
    await api('jobs/' + j.id + '/' + cmd, {});
  });
}
</script>
<template>
  <section class="request" :class="{ wide: mode === 'online' && !preview }">
    <div class="heading">
      <h2>{{ discovery ? '发现' : '点片' }}</h2>
      <div class="sources" v-if="!preview && !discovery">
        <button
          :aria-pressed="mode === 'online'"
          :disabled="busy"
          @click="
            mode = 'online';
            reset();
          "
        >
          在线点片
        </button>
        <button
          :aria-pressed="mode === 'catalog'"
          :disabled="busy"
          @click="
            mode = 'catalog';
            reset();
          "
        >
          公开片源
        </button>
        <button
          :aria-pressed="mode === 'bt'"
          :disabled="busy"
          @click="
            mode = 'bt';
            reset();
          "
        >
          磁力 / 种子
        </button>
      </div>
      <details v-if="disk" class="storage">
        <summary title="查看磁盘用量">可新增 {{ size(disk.available) }}</summary>
        <p>可新增 {{ size(disk.available) }}　·　剩余 {{ size(disk.free) }} / {{ size(disk.total) }}</p>
        <progress :value="disk.used" :max="disk.total" aria-label="磁盘使用量"></progress>
        <p>
          已用 {{ size(disk.used) }}　·　任务待写入 {{ size(disk.reserved) }}　·　系统预留
          {{ size(disk.reserve) }}
        </p>
      </details>
      <button class="history" @click="showRecords">
        <ListVideo />下载记录{{ jobs.length ? ' · ' + jobs.length : '' }}
      </button>
    </div>
    <VaultDiscovery v-if="discovery" :prefix="discovery" v-show="!preview" :locked="busy" :problem="error"
      @clear="reset" @select="select" />
    <Discovery
      v-else-if="mode === 'online'"
      v-show="!preview"
      :initial="initial"
      :available="disk?.available"
      :jobs="jobs"
      :locked="busy"
      :problem="error"
      @clear="reset"
      @submitted="refresh"
      @order="order"
      @records="showRecords"
      @play="emit('play', $event)"
    />
    <Catalog v-else-if="mode === 'catalog'" v-show="!preview" :locked="busy" @select="select" />
    <form v-else v-show="!preview" @submit.prevent="action(inspect)">
      <label
        >磁力链接<input
          v-model.trim="source"
          :disabled="busy"
          placeholder="magnet:?xt=urn:btih:…"
          @input="
            reset();
            if (file) file.value = '';
          "
      /></label>
      <label
        >或选择种子文件<input
          ref="file"
          type="file"
          accept=".torrent"
          :disabled="busy"
          @change="
            reset();
            source = '';
          "
      /></label>
      <button :disabled="busy || !!preview">{{ busy && !preview ? '读取中…' : '查看文件清单' }}</button>
      <p>
        磁力链接会通过 DHT 查找元数据。仅支持公开的 BT v1
        视频与字幕资源。确认后才下载，下载期间会向其他节点上传。
      </p>
    </form>
    <form v-if="preview && disk" @submit.prevent="action(confirm)" class="queue-row">
      <p v-if="discovery">仅下载下列文件。请核对是否为所选作品，下载期间会向其他节点上传分片。</p>
      <p role="alert" v-else-if="mode === 'online'">
        实际大小与目录不符，尚未下载。请核对文件和大小后重新确认。
      </p>
      <h2>{{ size(preview.size) }} · {{ preview.files.length }} 个文件</h2>
      <details :open="!!discovery">
        <summary>文件清单</summary>
        <p v-for="[n, b] in preview.files" :key="n">{{ n }} · {{ size(b) }}</p>
      </details>
      <label>入库文件夹名称<input required v-model.trim="title" placeholder="影片名 (年份)" /></label>
      <label v-if="!discovery"
        >目标片库<select v-model="target">
          <option value="Movies">电影</option>
          <option value="Series">剧集</option>
        </select></label
      >
      <p v-if="preview.size > disk.available" role="alert">空间不足，请先手动清理磁盘。</p>
      <p v-else>预计全部下载完成后剩余 {{ size(disk.free - disk.reserved - preview.size) }}</p>
      <p v-if="discovery === 'discovery'" class="shared-notice">
        将存入家庭电影库，有该片库访问权限的家人也能看到和播放。
      </p>
      <label class="agree"
        ><input type="checkbox" v-model="authorized" required />我有权下载、使用和分享这些文件</label
      >
      <button class="primary" :disabled="busy || !authorized || preview.size > disk.available">
        {{ discovery === 'discovery' ? '确认下载到家庭电影库' : '确认下载' }}
      </button>
      <button type="button" @click="reset" :disabled="busy">放弃预览</button>
    </form>
    <p v-if="error && (mode !== 'online' || preview)" role="alert">{{ error }}</p>
    <details v-if="limits && admin" class="limits">
      <summary>下载与上传限速</summary>
      <form @submit.prevent="action(applyLimits)" @input="saved = false">
        <label
          >下载上限 · KiB/s<input
            type="number"
            min="64"
            max="262144"
            v-model.number="limits.down"
            required
        /></label>
        <label
          >BT 上传上限 · KiB/s<input
            type="number"
            min="16"
            max="65536"
            v-model.number="limits.up"
            required
        /></label>
        <label
          >BT 连接数<input type="number" min="1" max="128" v-model.number="limits.peers" required
        /></label>
        <p>从下次开始或继续任务时生效。</p>
        <button :disabled="busy">{{ saved ? '已保存' : '保存限速' }}</button>
      </form>
    </details>
    <h2 ref="records">下载记录</h2>
    <p v-if="!jobs.length">还没有任务。</p>
    <div class="queue-row" v-for="j in jobs" :key="j.id">
      <strong
        ><span v-if="j.state === 'queued'">排队第 {{ j.position }} 位 · </span>{{ j.title }}</strong
      >
      <p>
        {{ j.target === 'Movies' ? '电影' : '剧集' }} · {{ size(j.size) }} ·
        {{ j.item ? '已识别，可播放' : labels[j.state] }}
      </p>
      <button class="primary" v-if="j.item" :disabled="busy" @click="emit('play', j.item)">
        播放已入库影片
      </button>
      <button
        v-else-if="admin && j.state === 'imported'"
        :disabled="busy"
        @click="
          action(async () => {
            await api('scan', {});
          })
        "
      >
        重新扫描片库
      </button>
      <template v-if="j.progress">
        <progress :value="j.progress.bytes" :max="j.size" aria-label="下载进度"></progress>
        <p>
          {{ ((j.progress.bytes * 100) / j.size).toFixed(1) }}% · 下载
          {{ (j.progress.down / 1048576).toFixed(2) }} MiB/s · 上传
          {{ (j.progress.up / 1048576).toFixed(2) }} MiB/s
          <span v-if="j.progress.down">
            · 预计剩余 {{ clock((j.size - j.progress.bytes) / j.progress.down) }}</span
          >
        </p>
      </template>
      <template v-if="admin">
        <button
          v-if="['running', 'queued'].includes(j.state)"
          @click="command(j, 'pause')"
          :disabled="busy"
        >
          暂停
        </button>
        <button
          v-if="['paused', 'error', 'cancelled'].includes(j.state)"
          @click="command(j, 'resume')"
          :disabled="busy"
        >
          继续下载
        </button>
        <button v-if="j.state === 'review'" :disabled="busy" @click="command(j, 'approve')">
          确认 {{ size(j.size) }} 并继续
        </button>
        <button
          v-if="['paused', 'error', 'queued', 'review'].includes(j.state)"
          @click="command(j, 'cancel')"
          :disabled="busy"
        >
          取消并保留文件
        </button>
        <button v-if="j.state === 'cancelled'" :disabled="busy" @click="clearFiles(j)">
          删除未完成文件
        </button>
        <button
          v-if="['imported', 'removed', 'discarded'].includes(j.state)"
          :disabled="busy"
          @click="command(j, 'forget')"
        >
          仅移除记录
        </button>
      </template>
    </div>
  </section>
</template>
<style scoped>
.request .shared-notice {
  color: #ffd49d;
  margin: 10px 0;
}
.request.wide {
  max-width: 1780px;
}

.request.wide .limits {
  max-width: 1024px;
  margin-inline: auto;
}
.request .heading {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 12px 22px;
  margin: 4px 0 18px;
}
.request .heading h2 {
  font-size: clamp(22px, 1.65vw, 32px);
  margin: 0;
  letter-spacing: 0.04em;
}
.heading .history {
  border-radius: 24px;
  font-size: 14px;
}
.storage {
  margin-left: auto;
  font-size: 14px;
}
.storage summary {
  padding-block: 10px;
}
.storage[open] {
  order: 4;
  flex-basis: 100%;
  margin: 0;
  padding: 4px 18px 10px;
  border-radius: 18px;
  background: var(--layer);
}
.storage[open] + .history,
.sources + .history {
  margin-left: auto;
}
.sources {
  display: flex;
  gap: 2px;
  align-items: center;
}
.sources button {
  font-size: 14px;
  color: var(--muted);
  background: transparent;
}
@media (max-width: 840px) {
  .request .heading {
    gap: 12px;
  }
  .sources {
    order: 3;
    flex-basis: 100%;
    justify-content: flex-start;
  }
  .sources button {
    background: var(--layer);
    padding-inline: 12px;
  }
  .sources {
    gap: 6px;
  }
}
@media (max-width: 540px) {
  .request .heading {
    gap: 10px 6px;
    margin-bottom: 12px;
  }
  .heading .history {
    padding-inline: 10px;
  }
  .storage summary {
    font-size: 12px;
  }
  .sources button {
    flex: 1;
    padding-inline: 2px;
    font-size: 13px;
    min-height: 42px;
  }
  .heading .history svg {
    display: none;
  }
}
.sources [aria-pressed='true'] {
  background: var(--selected);
  box-shadow: var(--rim);
  color: var(--ink);
}
.limits {
  margin-top: 24px;
}
.limits summary {
  padding: 12px 0;
}
.request .agree {
  display: flex;
  gap: 10px;
  align-items: center;
}
.request .agree input {
  width: 20px;
  min-height: 20px;
  margin: 0;
}
.request h2 {
  margin-block: 18px;
}
summary {
  cursor: pointer;
}
</style>
