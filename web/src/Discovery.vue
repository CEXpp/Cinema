<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { Search, ChevronRight, ArrowLeft, ArrowDownToLine, Check, Play } from 'lucide-vue-next';
import { api, errorText, size } from './api';

type Kind = 'movie' | 'series';
type Hit = { id: string; name: string; year: string; overview?: string; rating?: string };
type Release = {
  name: string;
  provider: string;
  quality: string;
  source: string;
  size: number;
  seeds: number | null;
};
type Details = {
  item: Hit;
  title: string;
  seasons: Record<string, number[]>;
  versions: Release[];
  partial: boolean;
};
type Job = { title: string; state: string; size: number; progress?: { bytes: number }; item?: string };
const props = defineProps<{
  initial: string;
  locked: boolean;
  available?: number;
  jobs: Job[];
  problem: string;
}>();
const emit = defineEmits<{
  order: [source: string, title: string, target: string, expected: number];
  play: [id: string];
  clear: [];
  records: [];
}>();
const kind = ref<Kind>('movie'),
  term = ref(props.initial),
  loading = ref(false),
  problem = ref(''),
  searched = ref('');
const hits = ref<Hit[]>([]),
  choice = ref<Hit>(),
  details = ref<Details>(),
  seasons = ref<Record<string, number[]>>({});
const season = ref(0),
  episode = ref(0),
  quality = ref(''),
  index = ref(0);
const queries = computed(() => Object.keys(seasons.value).map(Number));
const qualities = computed(() =>
  Array.from(new Set(details.value?.versions.map((r) => r.quality))).sort(
    (a, b) => (parseInt(b) || 0) - (parseInt(a) || 0),
  ),
);
const versions = computed(
  () => details.value?.versions.filter((r) => r.quality === quality.value) ?? [],
);
const selected = computed(() => versions.value[index.value]);
const job = computed(() =>
  props.jobs.find(
    (j) => j.title === details.value?.title && !['discarded', 'removed'].includes(j.state),
  ),
);
const status = computed(() => {
  const task = job.value;
  if (!task) return '';
  if (task.item) return '已入库，可直接播放';
  if (task.state === 'running')
    return '正在下载 · ' + Math.floor(((task.progress?.bytes || 0) * 100) / task.size) + '%';
  const names: Record<string, string> = {
    queued: '已加入队列',
    importing: '正在入库',
    imported: '下载完成，正在识别影片',
    paused: '任务已暂停',
    error: '下载失败，请查看记录后重试',
    cancelled: '已取消并保留文件',
  };
  return names[task.state] || '已有点片记录';
});
const tooLarge = computed(
  () => selected.value && props.available !== undefined && selected.value.size > props.available,
);
let ticket = 0;

function reset() {
  ++ticket;
  loading.value = false;
  problem.value = '';
  emit('clear');
  details.value = undefined;
  choice.value = undefined;
  seasons.value = {};
  season.value = 0;
  episode.value = 0;
}
async function search(next = kind.value) {
  reset();
  kind.value = next;
  hits.value = [];
  searched.value = '';
  const query = term.value.trim();
  if (!query) return;
  const current = ticket;
  loading.value = true;
  try {
    const result = await api<{ items: Hit[] }>('discover', { kind: next, query });
    if (current !== ticket) return;
    hits.value = result.items;
    searched.value = query;
  } catch (e) {
    if (current === ticket) problem.value = errorText(e);
  } finally {
    if (current === ticket) loading.value = false;
  }
}
async function open(hit: Hit, s = 0, e = 0) {
  const current = ++ticket;
  loading.value = true;
  problem.value = '';
  emit('clear');
  choice.value = hit;
  details.value = undefined;
  season.value = s;
  episode.value = e;
  try {
    const result = await api<Details>('discover', {
      kind: kind.value,
      id: hit.id,
      season: s || undefined,
      episode: e || undefined,
    });
    if (current !== ticket) return;
    seasons.value = result.seasons;
    if (kind.value === 'series' && !s && queries.value.length) {
      await open(hit, queries.value[0]);
      return;
    }
    details.value = result;
    quality.value = result.versions[0]?.quality ?? '';
    index.value = 0;
  } catch (e) {
    if (current === ticket) problem.value = errorText(e);
  } finally {
    if (current === ticket) loading.value = false;
  }
}
function pick(q: string) {
  quality.value = q;
  index.value = 0;
  emit('clear');
}
function order() {
  const r = selected.value;
  if (!r || !details.value || tooLarge.value || job.value || props.locked) return;
  emit('order', r.source, details.value.title, kind.value === 'movie' ? 'Movies' : 'Series', r.size);
}
onMounted(() => {
  if (props.initial) search();
});
</script>
<template>
  <section class="discover" aria-label="在线点片">
    <template v-if="!choice">
      <form class="finder" @submit.prevent="search()">
        <div class="types">
          <button type="button" :aria-pressed="kind === 'movie'" @click="search('movie')">电影</button>
          <button type="button" :aria-pressed="kind === 'series'" @click="search('series')">
            电视剧
          </button>
        </div>
        <input
          v-model="term"
          aria-label="在线片名"
          placeholder="中文名、原名或 IMDb 编号"
          required
          maxlength="100"
          type="search"
        />
        <button class="primary" :disabled="!term.trim() || loading"><Search :size="18" /> 搜索</button>
      </form>
      <p v-if="!loading && !searched && !problem">
        输入片名查找可下载版本。搜索只查询目录，确认点片后才会下载。
      </p>
      <p v-if="searched && !hits.length">
        没有找到「{{ searched }}」。可以切换电影和电视剧，或使用原名、IMDb 编号再试。
      </p>
      <div class="hits" v-if="hits.length">
        <button v-for="h in hits" :key="h.id" @click="open(h)">
          <span
            ><strong>{{ h.name }}</strong
            ><small>{{ h.year }} · {{ h.id }}</small></span
          ><ChevronRight :size="18" />
        </button>
      </div>
    </template>
    <template v-else>
      <button class="back" @click="reset" :disabled="locked">
        <ArrowLeft :size="17" /> 返回搜索结果
      </button>
      <h2>{{ choice.name }}</h2>
      <p>
        {{ choice.year }} · {{ choice.id }}
        <span v-if="details?.item.rating"> · IMDb {{ details.item.rating }}</span>
      </p>
      <details v-if="details?.item.overview">
        <summary>剧情简介</summary>
        <p>{{ details.item.overview }}</p>
      </details>
      <div v-if="queries.length" class="seasons">
        <select
          aria-label="季"
          :disabled="locked"
          :value="season"
          @change="open(choice, Number(($event.target as HTMLSelectElement).value))"
        >
          <option v-for="n in queries" :key="n" :value="n">第 {{ n }} 季</option>
        </select>
        <select
          aria-label="集"
          :disabled="locked"
          :value="episode"
          @change="open(choice, season, Number(($event.target as HTMLSelectElement).value))"
        >
          <option :value="0">整季资源</option>
          <option v-for="n in seasons[season]" :key="n" :value="n">第 {{ n }} 集</option>
        </select>
      </div>
      <template v-if="details">
        <div v-if="job" class="action">
          <p role="status"><Check :size="16" /> {{ status }}</p>
          <button class="primary" v-if="job.item" @click="emit('play', job.item)">
            <Play :size="16" /> 播放
          </button>
          <button @click="emit('records')">查看下载记录</button>
        </div>
        <template v-else>
          <p v-if="details.partial">部分片源暂时无法连接，当前只列出已返回的版本。</p>
          <template v-if="selected">
            <div class="pills" role="group" aria-label="清晰度">
              <button
                v-for="q in qualities"
                :key="q"
                :disabled="locked"
                :aria-pressed="q === quality"
                @click="pick(q)"
              >
                {{ q === '2160p' ? '4K · ' : '' }}{{ q }}
              </button>
            </div>
            <label
              >版本 · {{ versions.length }} 个可选
              <select :disabled="locked" v-model.number="index" @change="emit('clear')">
                <option v-for="(v, i) in versions" :key="v.source" :value="i">
                  {{ size(v.size) }} · {{ v.seeds === null ? v.provider : v.seeds + ' 做种' }} ·
                  {{ v.name }}
                </option>
              </select>
            </label>
            <div class="release">
              <strong>{{ selected.name }}</strong>
              <p>
                {{ selected.provider }} · {{ size(selected.size) }}
                <span v-if="selected.seeds !== null"> · {{ selected.seeds }} 做种</span>
              </p>
              <p v-if="selected.seeds === 0">暂未发现做种者，建议更换版本。</p>
              <p v-if="tooLarge" role="alert">可用空间不足，请切换版本或清理空间。</p>
              <div class="action">
                <p>
                  点击即确认你有权下载和使用该版本{{
                    selected.seeds === null ? '。' : '，并允许 BT 下载期间上传分片。'
                  }}完成后自动加入{{ kind === 'movie' ? '电影' : '剧集' }}库。
                </p>
                <button
                  class="primary"
                  :disabled="locked || tooLarge || available === undefined"
                  @click="order"
                >
                  <ArrowDownToLine :size="18" />{{ locked ? '核对文件中…' : '确认点片' }}
                </button>
              </div>
            </div>
          </template>
          <p v-else-if="kind === 'series' && !queries.length">暂未查到该剧的季集信息。</p>
          <p v-else>
            暂时没有匹配的{{ kind === 'movie' ? '电影' : episode ? '单集' : '整季' }}资源。{{
              kind === 'series'
                ? '可以切换季或集，或使用自己的种子。'
                : '可以查看公开片源或使用自己的种子。'
            }}
          </p>
          <button
            v-if="!selected || details.partial"
            :disabled="locked"
            @click="open(choice, season, episode)"
          >
            重新查询
          </button>
        </template>
      </template>
    </template>
    <p role="status" v-if="loading">{{ choice ? '核对片名和版本…' : '正在搜索…' }}</p>
    <p role="alert" v-if="problem || props.problem">{{ problem || props.problem }}</p>
    <button v-if="problem" @click="choice ? open(choice, season, episode) : search()">重试</button>
  </section>
</template>
<style scoped>
.discover {
  margin-block: 22px;
  min-width: 0;
  overflow-wrap: anywhere;
}
.finder,
.pills,
.seasons,
.action,
.types {
  display: flex;
  gap: 10px;
  flex-wrap: wrap;
  align-items: center;
}
.finder {
  padding: 6px;
  background: var(--layer);
  box-shadow: inset 0 0 0 1px var(--line);
  border-radius: 24px;
}
.types {
  gap: 2px;
}
.discover button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  border-radius: 24px;
}
.discover button[aria-pressed='true'] {
  box-shadow: var(--rim);
  background: var(--selected);
  color: var(--ink);
}
.request .finder input[type='search'] {
  flex: 1 1 185px;
  min-width: 0;
  margin: 0;
  box-shadow: none;
  background: transparent;
  border: 0;
}
.pills,
.seasons {
  margin-block: 22px 14px;
}
.seasons select {
  flex: 1;
  min-width: 110px;
}
.hits {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 300px), 1fr));
  gap: 10px;
  margin-top: 20px;
}
.hits button {
  text-align: left;
  min-height: 75px;
  justify-content: space-between;
  padding: 14px 20px;
  border-radius: var(--radius);
}
.hits span {
  min-width: 0;
}
.hits svg {
  flex: none;
  color: var(--muted);
}
small {
  display: block;
  color: var(--muted);
  margin-top: 3px;
  font-size: 13px;
}
.discover .back {
  padding-inline: 0;
  box-shadow: none;
  background: none;
  color: var(--accent);
}
.discover h2 {
  margin-bottom: 0;
}
.discover summary {
  cursor: pointer;
}
label select {
  display: block;
  width: 100%;
  margin-top: 8px;
  text-overflow: ellipsis;
}
.release {
  padding: 20px;
  background: linear-gradient(135deg, #c1e3ff12, transparent);
  box-shadow: inset 0 0 0 1px var(--line);
  border-radius: var(--radius);
}
.action {
  border-top: 1px solid var(--line);
  margin-top: 12px;
  padding-top: 12px;
}
.action p {
  flex: 1 1 260px;
  margin: 0;
  line-height: 1.8;
}
.action button.primary {
  min-width: 140px;
}
@media (max-width: 560px) {
  .types {
    width: 100%;
  }
  .types button {
    flex: 1;
  }
  .finder {
    gap: 4px;
  }
  .request .finder input[type='search'] {
    flex-basis: 120px;
  }
  .action button {
    width: 100%;
  }
  .release {
    padding: 15px;
  }
  .discover .pills {
    gap: 6px;
  }
  .pills button {
    padding-inline: 12px;
  }
}
</style>
