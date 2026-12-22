<script setup lang="ts">
import { ref, onMounted, onUnmounted } from 'vue';
import { api, errorText, size, clock } from './api';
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
  id: string;
  title: string;
  state: string;
  size: number;
  target: string;
  progress?: { bytes: number; down: number; up: number };
};
const labels: Record<string, string> = {
  queued: '等待中',
  running: '正在下载',
  stopping: '正在暂停',
  paused: '已暂停',
  error: '未完成，请检查空间、文件名和网络后重试',
  cancelled: '已取消，保留已有文件',
  removed: '影片已永久删除，可重新点片',
  imported: '已入库，等待媒体库扫描',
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
    const data = await api<{ disk: Disk; jobs: Row[] }>('jobs');
    disk.value = data.disk;
    jobs.value = data.jobs;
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
  const main = plan.files.find(([n]) => !/\.(srt|ass|ssa|vtt)$/i.test(n));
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
function command(j: Row, cmd: string) {
  action(async () => {
    await api('jobs/' + j.id + '/' + cmd, {});
  });
}
</script>
<template>
  <section class="request">
    <span class="overline">点片</span>
    <h2>添加到家庭片库</h2>
    <template v-if="disk">
      <p>可新增 {{ size(disk.available) }}　·　剩余 {{ size(disk.free) }} / {{ size(disk.total) }}</p>
      <progress :value="disk.used" :max="disk.total" aria-label="磁盘使用量"></progress>
      <p>
        已用 {{ size(disk.used) }}　·　任务待写入 {{ size(disk.reserved) }}　·　系统预留
        {{ size(disk.reserve) }}
      </p>
    </template>
    <form @submit.prevent="action(inspect)">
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
      <h2>{{ size(preview.size) }} · {{ preview.files.length }} 个文件</h2>
      <details>
        <summary>文件清单</summary>
        <p v-for="[n, b] in preview.files" :key="n">{{ n }} · {{ size(b) }}</p>
      </details>
      <label>入库文件夹名称<input required v-model.trim="title" placeholder="影片名 (年份)" /></label>
      <label
        >目标片库<select v-model="target">
          <option value="Movies">电影</option>
          <option value="Series">剧集</option>
        </select></label
      >
      <p v-if="preview.size > disk.available" role="alert">空间不足，请先手动清理磁盘。</p>
      <p v-else>预计全部下载完成后剩余 {{ size(disk.free - disk.reserved - preview.size) }}</p>
      <label class="agree"
        ><input type="checkbox" v-model="authorized" required />我有权下载、使用和分享这些文件</label
      >
      <button class="primary" :disabled="busy || !authorized || preview.size > disk.available">
        确认下载
      </button>
      <button type="button" @click="reset" :disabled="busy">放弃预览</button>
    </form>
    <p v-if="error" role="alert">{{ error }}</p>
    <h2>下载记录</h2>
    <p v-if="!jobs.length">还没有任务。</p>
    <div class="queue-row" v-for="j in jobs" :key="j.id">
      <strong>{{ j.title }}</strong>
      <p>{{ j.target === 'Movies' ? '电影' : '剧集' }} · {{ size(j.size) }} · {{ labels[j.state] }}</p>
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
      <button
        v-if="['paused', 'error', 'queued'].includes(j.state)"
        @click="command(j, 'cancel')"
        :disabled="busy"
      >
        取消并保留文件
      </button>
    </div>
  </section>
</template>
<style scoped>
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
