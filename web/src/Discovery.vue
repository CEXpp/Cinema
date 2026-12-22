<script setup lang="ts">
import { computed, onMounted, ref, nextTick } from 'vue';
import {
  Search,
  ChevronLeft,
  ChevronRight,
  ArrowLeft,
  ArrowDownToLine,
  Check,
  Play,
  X,
  ListOrdered,
  Plus,
  Star,
} from 'lucide-vue-next';
import { api, errorText, size } from './api';

type Kind = 'movie' | 'series';
type Hit = {
  id: string;
  name: string;
  year: string;
  overview?: string;
  rating?: string;
  moviedb_id?: number | string;
  genres?: string[];
  runtime?: string;
};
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
  submitted: [];
  records: [];
}>();
const kind = ref<Kind>('movie'),
  term = ref(props.initial),
  loading = ref(false),
  problem = ref(''),
  searched = ref('');
const hits = ref<Card[]>([]),
  choice = ref<Hit>(),
  details = ref<Details>(),
  seasons = ref<Record<string, number[]>>({});
const season = ref(0),
  episode = ref(0),
  quality = ref(''),
  index = ref(0);

type Card = Hit & { title?: string; season?: number; episode?: number; versions?: Release[] };
type Picked = { key: string; card: Card; version: Release; target: string; title: string };
const sort = ref('hot'),
  filterQuality = ref(''),
  genre = ref(''),
  page = ref(0),
  more = ref(false),
  total = ref(0);
const genres = [
  ['action', '动作'],
  ['adventure', '冒险'],
  ['animation', '动画'],
  ['comedy', '喜剧'],
  ['crime', '犯罪'],
  ['documentary', '纪录片'],
  ['drama', '剧情'],
  ['family', '家庭'],
  ['horror', '恐怖'],
  ['romance', '爱情'],
  ['sci-fi', '科幻'],
  ['thriller', '惊悚'],
];
type Label = { name?: string; overview?: string; tmdb?: number; year?: number };
const labels = ref<Record<string, Label>>({});
const tmdbLogo = new URL('./tmdb.svg', import.meta.url).href;
const shelves = [
  ['hot', '近期热门'],
  ['fresh', '今年新片'],
  ['rated', '高分精选'],
  ['date_added', '最近收录'],
  ['download_count', '经典热榜'],
];
const spotlight = ref(0),
  fallback = ref(false),
  stale = ref(false),
  chartYear = ref(0);
const broken = ref<Record<string, boolean>>({});
const featured = computed(() =>
  kind.value === 'movie' &&
  !searched.value &&
  !genre.value &&
  !filterQuality.value &&
  ['hot', 'fresh', 'rated'].includes(sort.value)
    ? hits.value[spotlight.value]
    : undefined,
);
const slides = computed(() => Math.min(hits.value.length, 6));
function shift(delta: number) {
  spotlight.value = (spotlight.value + delta + slides.value) % slides.value;
}
function localized(h: Hit) {
  const match = labels.value[h.id];
  if (!match || (match.tmdb && h.moviedb_id && match.tmdb !== Number(h.moviedb_id))) return;
  const year = Number(h.year.slice(0, 4));
  if (year && match.year && Math.abs(year - match.year) > 1) return;
  return match;
}
const display = (h: Hit) => localized(h)?.name || h.name;
const description = (h: Hit) => localized(h)?.overview || h.overview;
function tags(h: Hit) {
  const names =
    h.genres
      ?.map((tag) => genres.find(([k]) => k === tag.toLowerCase())?.[1])
      .filter(Boolean)
      .slice(0, 2) || [];
  return [h.year, ...names, h.runtime?.replace(/^(\d+) min$/, '$1 分钟')].filter(Boolean).join('  ·  ');
}
// Resolve the first row independently. Slow translations never block selecting a version.
function translate(cards: Hit[]) {
  const ids = [...new Set(cards.map((h) => h.id))].filter((id) => !labels.value[id]);
  const group = kind.value;
  const request = async (batch: string[]) => {
    try {
      const entries = await api<Record<string, Label>>('labels', { kind: group, ids: batch });
      Object.assign(labels.value, entries);
    } catch {
      /* Original titles remain available offline. */
    }
  };
  if (ids.length) void request(ids.splice(0, 6));
  while (ids.length) void request(ids.splice(0, 32));
}
const heading = computed(() =>
  searched.value
    ? '搜索结果'
    : kind.value === 'series'
      ? '剧集更新'
      : shelves.find(([id]) => id === sort.value)?.[1],
);
const context = computed(() => {
  if (searched.value) return '「' + searched.value + '」';
  if (kind.value === 'series') return '按收录时间排序';
  if (fallback.value) return '本页使用备用版本目录';
  if (stale.value) return '上游暂不可用，显示缓存榜单';
  if (!chartYear.value && ['hot', 'fresh'].includes(sort.value)) return '';
  if (sort.value === 'hot' && chartYear.value) return chartYear.value - 1 + ' – ' + chartYear.value;
  if (sort.value === 'fresh' && chartYear.value) return String(chartYear.value);
  if (sort.value === 'rated') return '评分 7.0 及以上';
  if (sort.value === 'download_count') return '按累计下载量排序';
  return '按收录时间排序';
});
function switchChart(key: string) {
  sort.value = key;
  clearSearch();
}

const basket = ref<Picked[]>([]),
  expanded = ref(false),
  sending = ref(false),
  batchError = ref(''),
  submitted = ref(0);
const preferred = ref<Record<string, string>>({});
const keyFor = (h: Card) => h.title?.split('[imdbid-').at(-1) || h.id;
const displayQuality = (v: Release) => (v.quality === '2160p' ? '4K' : v.quality);
const epName = (h: Card) =>
  h.season
    ? 'S' +
      String(h.season).padStart(2, '0') +
      (h.episode ? 'E' + String(h.episode).padStart(2, '0') : '')
    : h.year;
const position = (card: Card) => basket.value.findIndex((p) => p.key === keyFor(card));
const existing = (card: Card) =>
  card.title
    ? props.jobs.find(
        (j) =>
          !['removed', 'discarded'].includes(j.state) && j.title.endsWith('[imdbid-' + keyFor(card)),
      )
    : undefined;
function best(h: Card) {
  const versions = h.versions || [];
  const chosen = preferred.value[keyFor(h)] || basket.value[position(h)]?.version.source;
  return basket.value[position(h)]?.version ?? versions.find((v) => v.source === chosen) ?? versions[0];
}
function options(h: Card) {
  const v = best(h);
  return v && h.versions && !h.versions.some((o) => o.source === v.source)
    ? [v, ...h.versions]
    : h.versions;
}
function rank(v: Release) {
  return (v.seeds === 0 ? 20 : 0) + (['1080p', '720p', '2160p', '480p'].indexOf(v.quality) + 1 || 10);
}
function merge(cards: Card[]) {
  const known = new Map(hits.value.map((h) => [keyFor(h), h]));
  for (const h of cards) {
    const old = known.get(keyFor(h));
    const v = [...(old?.versions || []), ...(h.versions || [])];
    const unique = new Map(v.map((r) => [r.source, r]));
    const versions = [...unique.values()].sort(
      (a, b) => rank(a) - rank(b) || (b.seeds || 0) - (a.seeds || 0),
    );
    known.set(keyFor(h), { ...h, versions });
  }
  hits.value = [...known.values()];
}
async function browse(append = false) {
  const current = ++ticket;
  if (!append) {
    page.value = 0;
    spotlight.value = 0;
    fallback.value = stale.value = false;
    chartYear.value = 0;
    hits.value = [];
    more.value = false;
    total.value = 0;
  }
  loading.value = true;
  problem.value = '';
  searched.value = '';
  try {
    const n = page.value + 1;
    const options =
      kind.value === 'movie'
        ? { sort: sort.value, genre: genre.value, quality: filterQuality.value }
        : { sort: 'date_added' };
    const r = await api<{
      items: Card[];
      total: number | null;
      more: boolean;
      origin?: string;
      stale?: boolean;
      year?: number;
    }>('browse', {
      kind: kind.value,
      page: n,
      ...options,
    });
    if (current !== ticket) return;
    merge(r.items);
    total.value = r.total ?? 0;
    translate(r.items);
    fallback.value ||= r.origin === 'fallback';
    stale.value ||= !!r.stale;
    chartYear.value = r.year ?? 0;
    page.value = n;
    more.value = r.more;
  } catch (e) {
    if (current === ticket) problem.value = errorText(e);
  } finally {
    if (current === ticket) loading.value = false;
  }
}
function clearSearch() {
  term.value = '';
  search();
}
function changeVersion(card: Card, source: string) {
  preferred.value[keyFor(card)] = source;
  const entry = basket.value[position(card)],
    v = card.versions?.find((v) => v.source === source);
  if (entry && v) entry.version = v;
  batchError.value = '';
}
function toggle(h: Card, version = best(h)) {
  if (sending.value || props.locked) return;
  batchError.value = '';
  submitted.value = 0;
  if (existing(h) || !version || !h.title) {
    view(h);
    return;
  }
  const i = position(h);
  if (i >= 0) {
    basket.value.splice(i, 1);
    return;
  }
  if (basket.value.length >= 100) {
    batchError.value = '单批可选 100 项，请先提交这一批。';
    return;
  }
  basket.value.push({
    key: keyFor(h),
    card: h,
    title: h.title,
    version,
    target: kind.value === 'movie' ? 'Movies' : 'Series',
  });
}
function stageDetail() {
  if (!choice.value || !details.value || !selected.value) return;
  const card = {
    ...choice.value,
    title: details.value.title,
    season: season.value,
    episode: episode.value || undefined,
    versions: details.value.versions,
  };
  const entry = basket.value[position(card)];
  if (entry) {
    entry.version = selected.value;
    entry.title = card.title;
    entry.card = card;
  } else toggle(card, selected.value);
  preferred.value[keyFor(card)] = selected.value.source;
  back();
}
const reservation = (v: Release) => v.size + Math.min(16 * 1024 ** 2, Math.ceil(v.size / 100));
const reserved = computed(() => basket.value.reduce((n, p) => n + reservation(p.version), 0));
const enough = computed(() => props.available !== undefined && reserved.value <= props.available);
async function sendBatch() {
  if (!enough.value || sending.value || props.locked || !basket.value.length) return;
  sending.value = true;
  batchError.value = '';
  try {
    const data = basket.value.map(({ title, target, version }) => ({
      title,
      target,
      source: version.source,
      size: reservation(version),
      authorized: true,
    }));
    const result = await api<{ ids: string[] }>('batch', data);
    submitted.value = result.ids.length;
    basket.value = [];
    expanded.value = false;
    emit('submitted');
  } catch (e) {
    batchError.value = errorText(e);
  } finally {
    sending.value = false;
  }
}
let savedY = 0;
function view(card: Card) {
  savedY = window.scrollY;
  window.scrollTo(0, 0);
  open(card, card.season || 0, card.episode || 0);
}
function back() {
  reset();
  nextTick(() => window.scrollTo(0, savedY));
}
function hideImage(event: Event) {
  (event.target as HTMLImageElement).hidden = true;
}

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
    (j) =>
      details.value &&
      j.title.endsWith('[imdbid-' + details.value.title.split('[imdbid-').at(-1)) &&
      !['discarded', 'removed'].includes(j.state),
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
  if (!query) return browse();
  more.value = false;
  total.value = 0;
  page.value = 0;
  const current = ticket;
  loading.value = true;
  try {
    const result = await api<{ items: Hit[] }>('discover', { kind: next, query });
    if (current !== ticket) return;
    hits.value = result.items;
    translate(result.items);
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
  search();
});
</script>
<template>
  <section class="discover" :class="{ detail: choice }" aria-label="在线点片">
    <template v-if="!choice">
      <div class="discovery-bar">
        <div class="types" aria-label="影片类别">
          <button :aria-pressed="kind === 'movie'" @click="search('movie')">电影</button>
          <button :aria-pressed="kind === 'series'" @click="search('series')">电视剧</button>
        </div>
        <div class="charts" v-if="kind === 'movie' && !searched" aria-label="电影榜单">
          <button
            v-for="[key, label] in shelves"
            :key="key"
            :aria-pressed="sort === key"
            @click="switchChart(key)"
          >
            {{ label }}
          </button>
        </div>
        <button v-if="searched" class="back" @click="clearSearch">
          <ArrowLeft :size="17" />全部资源
        </button>
        <form class="finder" @submit.prevent="search()">
          <input
            v-model="term"
            aria-label="在线片名"
            placeholder="片名、原名或 IMDb 编号"
            @search="!term.trim() && clearSearch()"
            maxlength="100"
            type="search"
          />
          <button aria-label="搜索" :disabled="!term.trim() || loading"><Search /></button>
        </form>
      </div>
      <section v-if="featured" class="spotlight" aria-label="精选影片">
        <img
          class="scenery"
          :class="{ vertical: broken[featured.id] }"
          :key="featured.id"
          alt=""
          fetchpriority="high"
          :src="(broken[featured.id] ? '/api/poster/' : '/api/backdrop/') + featured.id"
          @error="broken[featured.id] ? hideImage($event) : (broken[featured.id] = true)"
        />
        <div class="story">
          <div class="film-facts">
            <span v-if="featured.rating"><Star fill="currentColor" />{{ featured.rating }}</span
            >{{ tags(featured) }}
          </div>
          <h2 :title="display(featured)">{{ display(featured) }}</h2>
          <div class="original" v-if="featured.name !== display(featured)">{{ featured.name }}</div>
          <p v-if="description(featured)">{{ description(featured) }}</p>
          <div class="spot-actions">
            <button
              v-if="!existing(featured)"
              class="pick"
              :disabled="sending || locked"
              :aria-pressed="position(featured) >= 0"
              @click="toggle(featured)"
            >
              <Check v-if="position(featured) >= 0" /><Plus v-else />
              {{ position(featured) >= 0 ? '已选 ' + (position(featured) + 1) : '加入待下载' }}
            </button>
            <button class="versions" @click="view(featured)">
              {{ existing(featured) ? '查看记录' : '详情与版本' }}<ChevronRight />
            </button>
          </div>
        </div>
        <div class="paging" v-if="slides > 1">
          <button aria-label="上一部推荐" @click="shift(-1)"><ChevronLeft /></button>
          <span aria-live="polite">{{ spotlight + 1 }} / {{ slides }}</span>
          <button aria-label="下一部推荐" @click="shift(1)"><ChevronRight /></button>
        </div>
      </section>
      <div
        v-else-if="
          loading &&
          !page &&
          !term.trim() &&
          !genre &&
          !filterQuality &&
          kind === 'movie' &&
          ['hot', 'fresh', 'rated'].includes(sort)
        "
        class="spotlight waiting"
        role="status"
      >
        正在核对近期影片和版本…
      </div>
      <div class="filters">
        <div class="chart-title">
          <h2>{{ heading }}</h2>
          <span :class="{ warning: fallback || stale }">{{ context }}</span>
        </div>
        <template v-if="!searched && kind === 'movie'">
          <select aria-label="题材" v-model="genre" @change="browse()">
            <option value="">全部类型</option>
            <option v-for="g in genres" :key="g[0]" :value="g[0]">{{ g[1] }}</option>
          </select>
          <select aria-label="筛选清晰度" v-model="filterQuality" @change="browse()">
            <option value="">全部画质</option>
            <option value="2160p">4K</option>
            <option>1080p</option>
            <option>720p</option>
          </select>
        </template>
        <small v-if="total"
          >目录共 {{ total.toLocaleString() }}{{ kind === 'series' ? ' 个版本' : ' 部' }}</small
        >
        <span class="tip" v-if="hits.length">{{
          searched ? '选择影片查看可用版本' : '点海报多选 · 按选择顺序下载'
        }}</span>
      </div>
      <p v-if="searched && !hits.length">
        没有找到「{{ searched }}」。可以切换电影和电视剧，或使用原名、IMDb 编号再试。
      </p>
      <p v-else-if="!loading && !searched && !hits.length && !problem">
        本页暂无匹配版本，试试其他筛选条件或继续加载。
      </p>
      <div class="wall" v-if="hits.length || (loading && !searched)" :aria-busy="loading">
        <article
          class="poster"
          v-for="(h, i) in hits"
          :key="keyFor(h)"
          :class="{ marked: position(h) >= 0 }"
        >
          <button
            class="cover plain"
            :aria-pressed="h.title && !existing(h) ? position(h) >= 0 : undefined"
            :aria-label="
              (existing(h) || !h.title ? '查看 ' : position(h) >= 0 ? '取消选择 ' : '选择 ') +
              display(h) +
              ' ' +
              epName(h)
            "
            :disabled="sending || locked"
            @click="toggle(h)"
          >
            <span class="fallback">{{ display(h) }}</span>
            <img
              alt=""
              :src="'/api/poster/' + h.id"
              :loading="i < 7 ? 'eager' : 'lazy'"
              decoding="async"
              @error="hideImage"
            />
            <span v-if="existing(h)" class="flag">{{ existing(h)?.item ? '已入库' : '已点片' }}</span>
            <span v-else-if="h.title" class="mark"
              ><template v-if="position(h) >= 0">{{ position(h) + 1 }}</template
              ><Plus v-else :size="18"
            /></span>
            <span class="episode" v-if="h.season">{{ epName(h) }}</span>
            <span v-else-if="h.rating" class="score"
              ><Star :size="13" fill="currentColor" />{{ h.rating }}</span
            >
          </button>
          <button
            class="caption plain"
            :title="display(h) + (display(h) === h.name ? '' : ' · ' + h.name) + ' · 查看详情'"
            @click="view(h)"
          >
            <strong>{{ display(h) }}</strong
            ><ChevronRight :size="15" />
          </button>
          <div class="specs">
            <span v-if="h.year">{{ h.year }}</span>
            <select
              v-if="h.versions?.length"
              :aria-label="display(h) + ' 版本'"
              :disabled="sending || !!existing(h)"
              :value="best(h)?.source"
              @change="changeVersion(h, ($event.target as HTMLSelectElement).value)"
            >
              <option v-for="v in options(h)" :key="v.source" :value="v.source">
                {{ displayQuality(v) }} · {{ size(v.size) }} · {{ v.seeds ?? '–' }} 做种 · {{ v.name }}
              </option>
            </select>
            <span v-else>{{ h.id }}</span>
          </div>
        </article>
        <template v-if="loading && !hits.length">
          <div v-for="n in 12" :key="n" class="ghost"></div>
        </template>
      </div>
      <div class="more" v-if="more && !problem && !searched">
        <button :disabled="loading" @click="browse(true)">{{ loading ? '加载中…' : '加载更多' }}</button>
      </div>
      <details class="credits">
        <summary>数据来源</summary>
        <p>
          近期榜单与搜索来自 Cinemeta。影片和剧集版本由各发布目录提供，海报和剧照来自 MetaHub。中文资料由
          Jellyfin 的 TMDB 服务提供，缺失的译名由 Wikidata 补充。
        </p>
        <a href="https://www.themoviedb.org/" target="_blank" rel="noopener noreferrer"
          ><img :src="tmdbLogo" alt="TMDB" /> The Movie Database</a
        >
        <p>This product uses the TMDB API but is not endorsed or certified by TMDB.</p>
      </details>
    </template>
    <template v-else>
      <button class="back" @click="back" :disabled="locked">
        <ArrowLeft :size="17" /> {{ searched ? '返回搜索结果' : '返回海报墙' }}
      </button>
      <h2>{{ display(choice) }}</h2>
      <p v-if="display(choice) !== choice.name">{{ choice.name }}</p>
      <p>
        {{ choice.year }} · {{ choice.id }}
        <span v-if="details?.item.rating"> · IMDb {{ details.item.rating }}</span>
      </p>
      <details v-if="description(choice) || details?.item.overview">
        <summary>剧情简介</summary>
        <p>{{ description(choice) || details?.item.overview }}</p>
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
                  v-if="selected.source.startsWith('btih:')"
                  :disabled="locked || tooLarge || sending"
                  @click="stageDetail"
                >
                  加入待下载
                </button>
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
    <button
      v-if="problem"
      @click="choice ? open(choice, season, episode) : page ? browse(true) : search()"
    >
      重试
    </button>
    <aside v-if="basket.length && !choice" class="tray" aria-label="待下载清单">
      <div class="chosen" v-if="expanded">
        <div v-for="(entry, n) in basket" :key="entry.key">
          <b>{{ n + 1 }}</b
          ><span>{{ display(entry.card) }} {{ epName(entry.card) }}</span>
          <small>{{ displayQuality(entry.version) }} · {{ size(entry.version.size) }}</small>
          <button
            :disabled="sending"
            :aria-label="'移除 ' + display(entry.card)"
            @click="
              basket.splice(n, 1);
              batchError = '';
            "
          >
            <X :size="17" />
          </button>
        </div>
      </div>
      <p role="alert" v-if="batchError">{{ batchError }}</p>
      <p role="alert" v-if="available !== undefined && !enough">
        剩余可用 {{ size(available) }}，请移除部分选择或切换画质。
      </p>
      <div class="tray-line">
        <button :aria-expanded="expanded" @click="expanded = !expanded">
          <ListOrdered :size="18" />已选 {{ basket.length }}
        </button>
        <button
          class="clear plain"
          :disabled="sending"
          @click="
            basket = [];
            expanded = false;
            batchError = '';
          "
        >
          清空
        </button>
        <span class="cost">预留 {{ size(reserved) }}</span>
        <button class="primary download" :disabled="sending || locked || !enough" @click="sendBatch">
          <ArrowDownToLine :size="17" />{{ sending ? '提交中…' : '下载 ' + basket.length + ' 项' }}
        </button>
      </div>
      <small
        >按勾选顺序逐一下载。点击下载即确认有权使用并分享所选资源。BT
        下载会上传分片，超过预留大小会暂停该项。</small
      >
    </aside>
    <div class="sent" v-if="submitted && !choice" role="status">
      <Check :size="18" />已按顺序加入 {{ submitted }} 项
      <button
        @click="
          submitted = 0;
          emit('records');
        "
      >
        查看队列
      </button>
      <button aria-label="关闭提示" @click="submitted = 0"><X :size="16" /></button>
    </div>
  </section>
</template>
<style scoped>
.discover {
  margin-block: 12px 22px;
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

.discover.detail {
  max-width: 850px;
  margin-inline: auto;
}

.filters,
.specs,
.more,
.tray-line,
.sent,
.chosen > div {
  display: flex;
  align-items: center;
  gap: 10px;
}
.filters {
  margin: 22px 0 16px;
  flex-wrap: wrap;
}
.filters select {
  flex: 0 1 auto;
  min-height: 40px;
  font-size: 14px;
  width: auto;
  max-width: 100%;
  border-radius: 21px;
  padding: 0 12px;
}
.filters small {
  margin-left: auto;
  font-variant-numeric: tabular-nums;
}
.wall {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(min(100%, clamp(154px, 13.1vw, 260px)), 1fr));
  gap: 28px clamp(14px, 1.6vw, 32px);
  margin-top: 20px;
}
.poster {
  min-width: 0;
}
.discover button.cover,
.ghost {
  position: relative;
  isolation: isolate;
  width: 100%;
  aspect-ratio: 2/3;
  overflow: hidden;
  padding: 0;
  background: linear-gradient(155deg, #294248, #10191e);
  border-radius: var(--radius);
  box-shadow: 0 6px 18px #0004;
  vertical-align: top;
}
.cover img,
.cover:after {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.cover:after {
  content: '';
  box-shadow:
    inset 0 0 0 1px #fff2,
    inset 0 1px #fff3;
  border-radius: inherit;
  background: linear-gradient(180deg, #0002, transparent 25%, transparent 70%, #0004);
}
.cover .fallback {
  padding: 20px 14px;
  font-size: 18px;
  font-weight: 600;
  line-height: 1.35;
  color: #ffffffcb;
}
.cover :is(.mark, .flag, .episode, .score) {
  position: absolute;
  z-index: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  color: white;
  font-size: 12px;
  font-weight: 650;
  border-radius: 18px;
  box-shadow:
    inset 0 1px 1px #ffffff52,
    0 3px 9px #0004;
  backdrop-filter: blur(12px);
  background: #081318a8;
}
.cover .mark,
.cover .flag {
  top: 10px;
  right: 10px;
}
.cover .mark {
  width: 32px;
  height: 32px;
  font-size: 16px;
}
.cover .score,
.cover .episode {
  left: 10px;
  bottom: 10px;
}
.cover .flag,
.cover .score,
.cover .episode {
  padding: 4px 10px;
}
.score svg {
  color: #ffdb8a;
}
.marked .cover .mark {
  background: var(--accent);
  color: #091824;
}
.discover .marked button.cover {
  box-shadow:
    0 0 0 3px var(--accent),
    0 5px 22px #77c4ff32;
}
.marked .cover:after {
  background: #3199de1c;
}
.discover .caption {
  aspect-ratio: auto;
  color: var(--ink);
  width: 100%;
  justify-content: space-between;
  box-shadow: none;
  font-size: 15px;
  min-height: 40px;
  padding: 3px 0 0;
  background: none;
  text-align: left;
}
.caption strong {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  font-weight: 600;
}
.caption svg {
  flex: none;
  color: var(--muted);
}
@media (hover: hover) {
  .discover .cover:hover {
    transform: translateY(-4px);
    box-shadow: var(--lit);
  }
  .discover .caption:hover {
    color: var(--accent);
  }
}
.specs {
  font-size: 13px;
  color: var(--muted);
  min-height: 34px;
  justify-content: space-between;
  gap: 6px;
}
.specs select {
  flex: 1;
  min-width: 0;
  max-width: 100%;
  min-height: 34px;
  display: block;
  border-radius: 10px;
  padding: 0 5px;
  font-size: 13px;
  color: var(--ink);
  text-overflow: ellipsis;
}
.more {
  justify-content: center;
  margin: 30px 0;
}
.tray,
.sent {
  z-index: 7;
  position: sticky;
  bottom: max(14px, env(safe-area-inset-bottom));
  margin: 20px auto 0;
  max-width: 790px;
  padding: 14px 16px;
  background: linear-gradient(145deg, #30464ae8, #0d191eed);
  border-radius: 24px;
  backdrop-filter: blur(24px);
  box-shadow:
    var(--rim),
    0 12px 42px #0008;
}
.sent {
  width: fit-content;
  max-width: 100%;
  flex-wrap: wrap;
}
.tray-line {
  flex-wrap: wrap;
  gap: 8px;
}
.tray-line .cost {
  margin-left: auto;
  font-size: 14px;
}
.tray-line .clear {
  background: none;
  padding-inline: 5px;
}
.tray small {
  font-size: 12px;
  line-height: 1.6;
  margin-top: 8px;
  color: #c2cfd5;
}
.tray .download {
  min-height: 44px;
}
.chosen {
  max-height: 42vh;
  overflow-y: auto;
  margin-bottom: 10px;
}
.chosen > div {
  padding: 6px;
  border-bottom: 1px solid var(--line);
  font-size: 14px;
}
.chosen small {
  margin: 0 0 0 auto;
  white-space: nowrap;
}
.chosen b {
  color: var(--accent);
}
.chosen button {
  padding: 0;
}
@media (max-width: 680px) {
  .wall {
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 18px 14px;
  }
  .filters {
    gap: 6px;
    margin: 16px 0;
  }
  .filters select {
    flex: 1;
    min-width: 0;
    font-size: 13px;
    padding: 0 5px;
    min-height: 44px;
  }
  .filters small {
    display: none;
  }
  .specs select {
    min-height: 40px;
  }
  .tray {
    padding: 12px;
    bottom: 8px;
  }
  .tray-line {
    gap: 4px;
    justify-content: space-between;
  }
  .tray-line button {
    padding-inline: 9px;
    font-size: 13px;
  }
  .tray-line .cost {
    order: 4;
    width: 100%;
    margin: 4px 0 0;
    font-size: 12px;
  }
  .tray .download {
    margin-left: auto;
  }
  .chosen > div {
    gap: 5px;
    padding-inline: 0;
  }
  .discover .caption {
    font-size: 14px;
    min-height: 44px;
  }
}
.cover .episode {
  min-height: 0;
  width: auto;
  margin: 0;
}
.discover .caption:focus-visible,
.discover button.cover:focus-visible {
  outline: 2px solid var(--accent);
  outline-offset: 4px;
}
.discover .clear {
  aspect-ratio: auto;
}
.tip {
  color: var(--muted);
  font-size: 13px;
  margin-left: 10px;
}
@media (max-width: 760px) {
  .tip {
    width: 100%;
    margin: 5px 0 0;
  }
}

.discovery-bar,
.charts,
.film-facts,
.story .spot-actions,
.paging,
.chart-title,
.credits a {
  display: flex;
  align-items: center;
}
.discovery-bar {
  gap: clamp(12px, 1.6vw, 34px);
  margin-bottom: 18px;
}
.discovery-bar .types {
  flex-wrap: nowrap;
  padding: 4px;
  background: var(--layer);
  border-radius: 30px;
  flex: none;
}
.discovery-bar .types button {
  background: transparent;
  color: var(--muted);
  font-weight: 600;
  padding-inline: 18px;
  font-size: 15px;
}
.charts {
  gap: clamp(6px, 1.3vw, 30px);
  white-space: nowrap;
}
.discover .charts button {
  position: relative;
  background: none;
  box-shadow: none;
  color: var(--muted);
  padding: 0 4px;
  font-size: 15px;
}
.discover .charts button:hover,
.discover .charts button[aria-pressed='true'] {
  color: var(--ink);
  background: none;
  box-shadow: none;
}
.charts button[aria-pressed='true']:after {
  content: '';
  height: 3px;
  border-radius: 5px;
  position: absolute;
  bottom: 0;
  left: 30%;
  right: 30%;
  background: var(--accent);
}
.discover .finder {
  margin-left: auto;
  flex-wrap: nowrap;
  width: clamp(246px, 25vw, 420px);
  gap: 0;
  padding: 3px 4px 3px 12px;
}
.discover .finder button {
  padding: 0;
  background: transparent;
  color: var(--ink);
}
.discover .finder button:not(:disabled) {
  background: var(--selected);
  box-shadow: var(--rim);
}
.discover .finder:focus-within {
  box-shadow: inset 0 0 0 1px var(--accent);
}
.discover .finder input[type='search'] {
  padding: 0 6px;
  min-height: 40px;
  font-size: 14px;
  outline: none;
}
.spotlight {
  position: relative;
  isolation: isolate;
  overflow: hidden;
  background: linear-gradient(120deg, #20363c, #112029);
  border-radius: calc(var(--radius) + 8px);
  display: flex;
  align-items: center;
  min-height: clamp(282px, 23.5vw, 386px);
  margin-bottom: 28px;
}
.spotlight.waiting {
  justify-content: center;
  color: var(--muted);
  font-size: 14px;
}
.scenery {
  position: absolute;
  right: 0;
  top: 0;
  z-index: -2;
  object-fit: cover;
  width: 74%;
  height: 100%;
  object-position: center 32%;
}
.scenery.vertical {
  width: 40%;
  object-fit: contain;
  object-position: 60% center;
}
.spotlight:before,
.spotlight:after {
  position: absolute;
  inset: 0;
  content: '';
  pointer-events: none;
  border-radius: inherit;
}
.spotlight:before {
  z-index: -1;
  background:
    linear-gradient(90deg, #101e24 0%, #101e24 26%, #101e24eb 34%, #101e2400 70%),
    linear-gradient(0deg, #08151cc4, transparent 60%);
}
.spotlight:after {
  box-shadow:
    inset 0 0 0 1px #ffffff24,
    inset 0 1px 1px #fff3;
}
.story {
  padding: clamp(24px, 2.4vw, 44px) clamp(24px, 3.1vw, 56px);
  max-width: 55%;
  text-shadow: 0 2px 8px #05131a99;
}
.film-facts {
  font-size: 14px;
  color: #e2ebef;
  gap: 15px;
  white-space: pre-wrap;
  line-height: 1.65;
}
.film-facts span {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: #ffda88;
  font-weight: 650;
}
.film-facts svg {
  width: 16px;
  height: 16px;
}
.discover .story h2 {
  font-weight: 700;
  letter-spacing: 0.015em;
  line-height: 1.22;
  font-size: clamp(32px, 3.15vw, 58px);
  margin: 12px 0 0;
  text-wrap: balance;
}
.story p,
.story h2 {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
}
.original {
  color: #c3cdd2;
  font-size: 14px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  margin-top: 6px;
}
.story p {
  color: #d6e0e5;
  line-height: 1.7;
  margin: 12px 0 0;
  font-size: clamp(14px, 1vw, 17px);
  max-width: 560px;
}
.spot-actions {
  gap: 12px;
  margin-top: 22px;
}
.spot-actions button,
.paging button {
  backdrop-filter: blur(18px);
  box-shadow:
    inset 0 0 0 1px #fff2,
    inset 0 1px 1px #fff4;
  background: #ffffff1a;
}
.spot-actions button {
  font-size: 14px;
  min-height: 44px;
  padding-inline: 18px;
  font-weight: 600;
}
.discover button.pick {
  color: #10202a;
  background: #f4f9fe;
}
.spot-actions button:hover,
.paging button:hover {
  box-shadow: var(--lit);
}
.paging {
  position: absolute;
  bottom: 22px;
  right: 24px;
  gap: 12px;
  font-variant-numeric: tabular-nums;
  font-size: 13px;
  text-shadow: 0 1px 3px #000;
}
.paging button {
  padding: 0;
  background: #0a151c77;
}
.chart-title {
  gap: 14px;
  flex-wrap: wrap;
  margin-right: auto;
}
.discover .chart-title h2 {
  font-size: clamp(19px, 1.5vw, 26px);
  margin: 0;
}
.chart-title span {
  font-size: 14px;
  color: var(--muted);
}
.chart-title span.warning {
  color: #f3ce91;
}
.credits {
  font-size: 13px;
  margin: 24px 0;
  color: var(--muted);
}
.credits a {
  width: fit-content;
  color: inherit;
  gap: 14px;
  margin-block: 14px;
  text-decoration: none;
}
.credits img {
  width: 100px;
  max-height: 42px;
}
.credits p {
  font-size: 13px;
}
@media (max-width: 1080px) {
  .discovery-bar {
    flex-wrap: wrap;
    gap: 10px 16px;
  }
  .charts {
    order: 3;
    width: 100%;
    gap: 24px;
  }
  .discovery-bar .finder {
    width: min(44%, 380px);
  }
  .story {
    max-width: 65%;
  }
  .filters .tip {
    display: none;
  }
}
@media (max-width: 760px) {
  .discovery-bar {
    gap: 8px;
    margin-bottom: 14px;
  }
  .discovery-bar .types {
    width: auto;
  }
  .discovery-bar .types button {
    font-size: 14px;
    padding-inline: 11px;
    flex: auto;
  }
  .discovery-bar .finder {
    flex: 1;
    min-width: 130px;
    width: auto;
  }
  .discovery-bar .finder input[type='search'] {
    font-size: 16px;
  }
  .charts {
    gap: 8px;
    justify-content: space-between;
    overflow: auto;
    scrollbar-width: none;
  }
  .discover .charts button {
    font-size: 14px;
    padding: 0 1px;
    min-height: 44px;
  }
  .spotlight {
    min-height: 320px;
    align-items: end;
    margin-bottom: 20px;
  }
  .scenery {
    width: 100%;
    object-position: center 22%;
  }
  .scenery.vertical {
    width: 100%;
    object-position: right top;
  }
  .spotlight:before {
    background: linear-gradient(0deg, #09171dfc 0%, #09171dd9 33%, #09171d00 90%);
  }
  .story {
    padding: 20px 16px;
    max-width: 100%;
    width: 100%;
  }
  .story .film-facts {
    font-size: 12px;
    gap: 10px;
  }
  .discover .story h2 {
    font-size: 26px;
    margin-top: 7px;
  }
  .story p {
    display: none;
  }
  .original {
    font-size: 12px;
  }
  .paging {
    right: 12px;
    top: 12px;
    bottom: auto;
    gap: 6px;
  }
  .paging button {
    width: 44px;
    height: 44px;
  }
  .spot-actions {
    gap: 8px;
    margin-top: 16px;
  }
  .spot-actions button {
    font-size: 13px;
    padding-inline: 12px;
  }
  .chart-title {
    gap: 8px;
  }
  .chart-title span {
    font-size: 12px;
  }
}
@media (max-width: 545px) {
  .chart-title {
    flex-basis: 100%;
    margin-bottom: 6px;
  }
  .discovery-bar .types button {
    font-size: 13px;
    padding-inline: 9px;
  }
  .discovery-bar .finder {
    padding-left: 4px;
  }
  .discovery-bar .finder input::placeholder {
    font-size: 13px;
  }
  .discovery-bar .back {
    order: 3;
    flex-basis: 100%;
    justify-content: flex-start;
  }
}
@media (max-width: 372px) {
  .charts {
    gap: 5px;
  }
  .discover .charts button {
    font-size: 12px;
  }
  .spot-actions button {
    padding-inline: 8px;
  }
}
.discovery-bar .types button[aria-pressed='true'] {
  color: var(--ink);
}
@media (max-width: 545px) {
  .discover .discovery-bar .finder input[type='search'] {
    padding: 0 2px;
    font-size: 14px;
  }
}
</style>
