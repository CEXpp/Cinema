<script setup lang="ts">
import { computed, ref, watch, onMounted, onUnmounted, nextTick } from 'vue';
import {
  Play,
  Heart,
  Search,
  X,
  ChevronLeft,
  Eye,
  EyeOff,
  Trash2,
  LockKeyhole,
  UserRound,
  Clapperboard,
} from 'lucide-vue-next';
import Emblem from './Emblem.vue';
import CinemaHome from './Home.vue';
import FilmTile from './FilmTile.vue';
import Shelf from './Shelf.vue';
import type { Collection } from './library';
import {
  api,
  type User,
  type Film,
  type Playback,
  type Page,
  art,
  title,
  clock,
  size,
  errorText,
} from './api';
import Account from './Account.vue';
import Player from './Player.vue';
import Transfers from './Transfers.vue';

const privateMode = ref(false);
const user = ref<User>(),
  login = ref(''),
  password = ref(''),
  waiting = ref(true),
  error = ref(''),
  loading = ref(false);
const nav = [
  { id: 'home', name: '首页' },
  { id: 'movies', name: '电影' },
  { id: 'series', name: '剧集' },
  { id: 'favorites', name: '收藏' },
];
const revealed = ref(false),
  searchBox = ref<HTMLInputElement>(),
  prior = ref('home');
const recentQueries = ref<string[]>([]),
  studio = ref(''),
  collection = ref('');
const isSearch = computed(() => tab.value === 'search');
const queryReady = computed(() => query.value.trim().length > 0);
const homeVersion = ref(0);
const profile = ref(false),
  genres = ref<string[]>([]),
  genre = ref(''),
  sort = ref('recent'),
  watched = ref(''),
  year = ref(''),
  filterOpen = ref(false);
const years = Array.from({ length: 128 }, (_, i) => new Date().getFullYear() + 1 - i);
const tab = ref('home'),
  query = ref(''),
  films = ref<Film[]>([]),
  resume = ref<Film[]>([]),
  upcoming = ref<Film[]>([]),
  total = ref(0);
const nextEpisodes = computed(() =>
  upcoming.value.filter((episode) => !resume.value.some((film) => film.id === episode.id)),
);
const inHistory = computed(() => tab.value === 'history');
const isTransfer = computed(() => tab.value === 'transfer' || tab.value === 'discover');
const isHome = computed(() => tab.value === 'home' && !query.value.trim());
const currentTitle = computed(
  () =>
    collection.value ||
    (inHistory.value ? '观看记录' : nav.find((n) => n.id === tab.value)?.name || '全部影片'),
);
const countText = computed(
  () =>
    total.value.toLocaleString('zh-CN') +
    (tab.value === 'series' ? ' 部剧集' : tab.value === 'movies' ? ' 部电影' : ' 项'),
);
const filtered = computed(
  () => !!(genre.value || year.value || watched.value || sort.value !== 'recent' || studio.value),
);
const modal = ref<HTMLDialogElement>(),
  detail = ref<Film>(),
  episodes = ref<Film[]>([]),
  episodesTotal = ref(0),
  modalError = ref('');
const playback = ref<Playback>(),
  opening = ref(false);
let seq = 0,
  timer = 0;
async function loadResume() {
  try {
    return await api<Page>('items?kind=resume');
  } catch {
    await new Promise((r) => window.setTimeout(r, 650));
    if (!user.value) return null;
    return api<Page>('items?kind=resume').catch(() => null);
  }
}
async function browse(more = false) {
  if (!user.value || isTransfer.value) return;
  const token = ++seq;
  loading.value = true;
  error.value = '';
  const params = new URLSearchParams({
    kind: isSearch.value || tab.value === 'collection' ? 'home' : tab.value,
    studio: studio.value,
    q: query.value.trim(),
    ...(!isHome.value && !inHistory.value
      ? { genre: genre.value, sort: sort.value, watched: watched.value, year: year.value }
      : {}),
    start: String(more ? films.value.length : 0),
  });
  try {
    const [p, r] = await Promise.all([
      api<Page>('items?' + params),
      (isHome.value || inHistory.value) && !more ? loadResume() : null,
    ]);
    if (token !== seq) return;
    films.value = more ? films.value.concat(p.items) : p.items;
    if (r) resume.value = r.items;
    total.value = p.total ?? p.items.length;
    if (isHome.value && !more) {
      upcoming.value = [];
      api<Page>('items?kind=next')
        .then((result) => {
          if (token === seq && isHome.value) upcoming.value = result.items;
        })
        .catch(() => {});
    }
  } catch (e) {
    if (token === seq) error.value = errorText(e);
  } finally {
    if (token === seq) loading.value = false;
  }
}
watch(user, (value) => {
  genres.value = [];
  if (value)
    api<string[]>('genres')
      .then((g) => {
        if (value === user.value) genres.value = g;
      })
      .catch(() => {});
});
function clearFilters() {
  genre.value = '';
  studio.value = '';
  collection.value = '';
  sort.value = 'recent';
  year.value = '';
  watched.value = '';
}
watch([tab, query, genre, sort, watched, year, studio], () => {
  ++seq;
  clearTimeout(timer);
  films.value = [];
  total.value = 0;
  error.value = '';
  loading.value = !isTransfer.value;
  timer = window.setTimeout(() => browse(), query.value ? 240 : 0);
});
const onlineTerm = ref('');
function go(id: string, online = '') {
  onlineTerm.value = online;
  filterOpen.value = false;
  clearFilters();
  profile.value = false;
  tab.value = id;
  query.value = '';
  window.scrollTo(0, 0);
}
function visit(group: Collection) {
  go(group.tab || 'collection');
  if (group.genre) genre.value = group.genre;
  if (group.studio) studio.value = group.studio;
  if (group.sort) sort.value = group.sort;
  if (!group.tab) collection.value = group.label;
}
async function startSearch() {
  prior.value = tab.value === 'collection' ? 'home' : tab.value;
  go('search');
  await nextTick();
  searchBox.value?.focus();
}
function remember() {
  const term = query.value.trim();
  if (!term || user.value?.private) return;
  recentQueries.value = [term, ...recentQueries.value.filter((v) => v !== term)].slice(0, 6);
}
function keys(e: KeyboardEvent) {
  if (!user.value || profile.value || playback.value || modal.value?.open || e.defaultPrevented) return;
  if (e.key === 'Escape') {
    if (isSearch.value && query.value) query.value = '';
    else if (isSearch.value) go(prior.value);
    else if (filterOpen.value) filterOpen.value = false;
    else if (tab.value === 'collection' || inHistory.value) go('home');
  }
  if (
    e.key === '/' &&
    !isSearch.value &&
    !e.metaKey &&
    !e.altKey &&
    !e.ctrlKey &&
    !(e.target instanceof HTMLInputElement)
  ) {
    e.preventDefault();
    startSearch();
  }
}
async function signin() {
  waiting.value = true;
  error.value = '';
  try {
    user.value = await api<User>('session', { username: login.value, password: password.value });
    password.value = '';
    revealed.value = false;
    await browse();
  } catch (e) {
    error.value = errorText(e);
  } finally {
    waiting.value = false;
  }
}
function reset() {
  seq++;
  recentQueries.value = [];
  revealed.value = false;
  modal.value?.close();
  profile.value = false;
  genres.value = [];
  login.value = '';
  password.value = '';
  user.value = undefined;
  detail.value = undefined;
  playback.value = undefined;
  resume.value = [];
  upcoming.value = [];
  films.value = [];
  go('home');
}
async function logout() {
  try {
    await api('session', undefined, 'DELETE');
    reset();
  } catch (e) {
    error.value = errorText(e);
  }
}
onMounted(async () => {
  window.addEventListener('signedout', reset);
  window.addEventListener('keydown', keys);
  api<{ private: boolean }>('mode')
    .then((m) => {
      privateMode.value = m.private;
    })
    .catch(() => {});
  try {
    user.value = await api<User>('session');
    await browse();
  } catch {
    // The initial session check can finish after autofill or manual input.
    user.value = undefined;
  } finally {
    waiting.value = false;
  }
});
onUnmounted(() => {
  clearTimeout(timer);
  window.removeEventListener('signedout', reset);
  window.removeEventListener('keydown', keys);
});
async function loadEpisodes(f: Film) {
  const page = await api<Page>('items?kind=episodes&parent=' + f.id + '&start=' + episodes.value.length);
  if (detail.value?.id === f.id) {
    episodes.value.push(...page.items);
    episodesTotal.value = page.total;
  }
}
async function show(f: Film) {
  if (isSearch.value) remember();
  detail.value = f;
  episodes.value = [];
  modalError.value = '';
  episodesTotal.value = 0;
  await nextTick();
  modal.value?.showModal();
  if (f.type === 'Series')
    try {
      await loadEpisodes(f);
    } catch (e) {
      modalError.value = errorText(e);
    }
}
async function play(f: Film, fromStart = false) {
  if (f.type === 'Series') return show(f);
  return openPlayback(f.id, fromStart);
}
async function openPlayback(id: string, fromStart = false) {
  if (opening.value) return;
  opening.value = true;
  modalError.value = '';
  error.value = '';
  try {
    const data = await api<Playback>('play/' + id, {});
    if (fromStart) data.item.position = 0;
    modal.value?.close();
    playback.value = data;
  } catch (e) {
    if (modal.value?.open) modalError.value = errorText(e);
    else error.value = errorText(e);
  } finally {
    opening.value = false;
  }
}
async function removeMovie(f: Film) {
  if (opening.value) return;
  opening.value = true;
  modalError.value = '';
  try {
    const e = await api<{ id: string; title: string; count: number; bytes: number }>(
      'remove/' + f.id,
      {},
    );
    if (!modal.value?.open || detail.value?.id !== f.id) return;
    if (
      !confirm(
        '移入回收站？\n' +
          e.title +
          ' · ' +
          e.count +
          ' 个文件，共 ' +
          size(e.bytes) +
          '。\n可在账号设置中恢复，永久删除后才会释放空间。',
      )
    )
      return;
    await api('trash/' + e.id, { confirm: e.title });
    films.value = films.value.filter((m) => m.id !== f.id);
    resume.value = resume.value.filter((m) => m.id !== f.id);
    total.value = Math.max(0, total.value - 1);
    homeVersion.value++;
    modal.value?.close();
  } catch (e) {
    modalError.value = errorText(e);
  } finally {
    opening.value = false;
  }
}
async function toggle(f: Film) {
  try {
    const val = await api<boolean>('favorites/' + f.id, !f.favorite);
    for (const entry of [...films.value, ...resume.value, ...upcoming.value, f])
      if (entry.id === f.id) entry.favorite = val;
    if (!val && tab.value === 'favorites') await browse();
  } catch (e) {
    if (modal.value?.open) modalError.value = errorText(e);
    else error.value = errorText(e);
  }
}
function label(f: Film) {
  return f.type === 'Series' ? '查看剧集' : f.position ? '继续播放  ' + clock(f.position) : '立即播放';
}
function missing(e: Event) {
  (e.target as HTMLImageElement).hidden = true;
}
</script>

<template>
  <main v-if="!user" class="entry">
    <div class="welcome-art"><Emblem /></div>
    <form @submit.prevent="signin" class="signin">
      <h1>{{ privateMode ? '独立片库' : '家庭影院' }}</h1>
      <div class="field glass">
        <UserRound aria-hidden="true" />
        <input
          v-model.trim="login"
          name="username"
          aria-label="账号"
          required
          autocomplete="username"
          placeholder="Jellyfin 账号"
        />
      </div>
      <div class="field glass">
        <LockKeyhole aria-hidden="true" />
        <input
          v-model="password"
          name="password"
          aria-label="密码"
          :type="revealed ? 'text' : 'password'"
          required
          autocomplete="current-password"
          placeholder="密码"
        />
        <button
          type="button"
          class="plain"
          :aria-label="revealed ? '隐藏密码' : '显示密码'"
          @click="revealed = !revealed"
        >
          <EyeOff v-if="revealed" /><Eye v-else />
        </button>
      </div>
      <p v-if="error" role="alert">{{ error }}</p>
      <button type="submit" class="primary glass" :disabled="waiting">
        {{ waiting ? '正在连接…' : '进入影院' }}
      </button>
    </form>
  </main>
  <template v-else>
    <header v-if="isSearch" class="searchbar">
      <button class="icon" aria-label="返回" @click="go(prior)"><ChevronLeft /></button>
      <form @submit.prevent="remember" class="field search glass">
        <Search />
        <input
          type="search"
          aria-label="搜索片库"
          ref="searchBox"
          maxlength="80"
          :placeholder="user.private ? '搜索片名或编号' : '搜索电影、剧集'"
          v-model="query"
        />
        <button
          class="plain"
          v-if="query"
          type="button"
          aria-label="清空搜索"
          @click="
            query = '';
            searchBox?.focus();
          "
        >
          <X />
        </button>
      </form>
    </header>
    <header v-else>
      <button class="icon" aria-label="搜索片库" title="搜索片库  /" @click="startSearch">
        <Search />
      </button>
      <nav aria-label="主导航" :class="{ extended: user.request && user.discover }">
        <button
          v-for="n in nav"
          :key="n.id"
          :aria-current="tab === n.id ? 'page' : undefined"
          @click="go(n.id)"
        >
          {{ n.name }}
        </button>
        <button
          v-if="user.request"
          :aria-current="tab === 'transfer' ? 'page' : undefined"
          @click="go('transfer')"
        >
          点片
        </button>
        <button
          v-if="user.discover"
          :aria-current="tab === 'discover' ? 'page' : undefined"
          @click="go('discover')"
        >
          发现
        </button>
      </nav>
      <button class="icon account" aria-label="账号设置" title="设置" @click="profile = true">
        <svg
          viewBox="0 0 28 28"
          fill="none"
          stroke="currentColor"
          stroke-width="1.65"
          stroke-linejoin="round"
          stroke-linecap="round"
          aria-hidden="true"
        >
          <path d="M25 13 19.7 4H8.2L2.4 14l5.8 10h11.5l3.9-6.6M18 14h7" />
          <circle cx="14" cy="14" r="3.8" />
        </svg>
      </button>
    </header>
    <Account
      v-if="profile"
      :user="user"
      @close="profile = false"
      @signedout="reset"
      @history="go('history')"
      @logout="
        profile = false;
        logout();
      "
    />
    <main class="library" :key="tab">
      <div v-if="error" class="notice" role="alert">
        {{ error }}<button @click="browse()">重试</button>
      </div>
      <Transfers
        v-if="(tab === 'transfer' && user.request) || (tab === 'discover' && user.discover)"
        :initial="onlineTerm"
        :admin="user.admin || !!user.discover"
        :discovery="tab === 'discover' ? (user.private ? 'vault' : 'discovery') : undefined"
        @play="openPlayback"
      />
      <template v-else-if="isHome">
        <CinemaHome
          :key="homeVersion"
          v-if="films.length || resume.length || nextEpisodes.length"
          :films="films"
          :genres="genres"
          :resume="resume"
          :next="nextEpisodes"
          :total="total"
          @visit="visit"
          @show="show"
          @play="play"
        />
        <div v-else-if="!loading && !error" class="empty">
          <Clapperboard />
          <h2>片库暂时没有影片</h2>
          <button v-if="user.request" @click="go('transfer')">去点片</button
          ><button v-else @click="browse()">刷新片库</button>
        </div>
      </template>
      <template v-else>
        <div
          class="history-chips"
          v-if="isSearch && (recentQueries.length || (user.request && queryReady))"
        >
          <button
            class="primary"
            v-if="user.request && queryReady"
            @click="go('transfer', query.trim())"
          >
            在线点片 · {{ query.trim().slice(0, 20) }}
          </button>
          <button v-for="term in recentQueries" :key="term" @click="query = term">{{ term }}</button>
          <button
            v-if="recentQueries.length"
            class="danger"
            aria-label="清除搜索记录"
            @click="recentQueries = []"
          >
            <Trash2 />
          </button>
        </div>
        <Shelf v-if="inHistory && resume.length" heading="继续观看">
          <FilmTile shape="resume" v-for="f in resume" :key="f.id" :film="f" @click="play(f)" />
        </Shelf>
        <section class="collection" :aria-label="isSearch ? '搜索片库' : currentTitle">
          <div class="toolbar">
            <template v-if="isSearch"
              ><h2>{{ queryReady ? '搜索结果' : '最近入库' }}</h2></template
            >
            <template v-else-if="inHistory"
              ><button class="link" @click="go('home')"><ChevronLeft />首页</button>
              <h2>已看完</h2></template
            >
            <template v-else>
              <button v-if="tab === 'collection'" class="icon" aria-label="返回首页" @click="go('home')">
                <ChevronLeft />
              </button>
              <button
                class="filter-pill"
                :aria-pressed="!filtered"
                @click="
                  clearFilters();
                  filterOpen = false;
                "
              >
                全部
              </button>
              <button
                class="filter-pill"
                aria-label="筛选与排序"
                :aria-pressed="filterOpen || filtered"
                :aria-expanded="filterOpen"
                @click="filterOpen = !filterOpen"
              >
                筛选
              </button>
              <span class="scope" v-if="collection">{{ collection }}</span>
            </template>
            <span v-if="!loading" class="count">{{ countText }}</span>
          </div>
          <div v-if="filterOpen" class="filters">
            <select v-model="sort" aria-label="排序">
              <option value="recent">最近入库</option>
              <option value="popular">播放次数</option>
              <option value="rating">评分优先</option>
              <option value="year">上映年份</option>
              <option value="duration">片长优先</option>
              <option value="title">按名称排序</option>
            </select>
            <select v-model="genre" @change="if (!studio) collection = genre;" aria-label="类型">
              <option value="">全部类型</option>
              <option v-for="g in genres" :key="g">{{ g }}</option>
            </select>
            <select v-model="year" aria-label="年份">
              <option value="">全部年份</option>
              <option v-for="y in years" :key="y" :value="String(y)">{{ y }}</option>
            </select>
            <select v-model="watched" aria-label="观看状态">
              <option value="">观看状态</option>
              <option value="no">未看完</option>
              <option value="yes">已看完</option>
            </select>
            <button @click="clearFilters">重置</button>
          </div>

          <div class="grid">
            <FilmTile v-for="f in films" :film="f" :key="f.id" @click="show(f)" />
          </div>
          <button
            class="more"
            v-if="!loading && films.length && films.length < total"
            @click="browse(true)"
          >
            加载更多
          </button>
          <p v-if="!loading && !films.length && !error" class="empty">
            {{
              queryReady
                ? '没有匹配的影片'
                : inHistory
                  ? '看完的影片会显示在这里。'
                  : filtered
                    ? '没有符合条件的影片，请调整筛选条件。'
                    : tab === 'favorites'
                      ? '在详情页点亮爱心，即可收藏。'
                      : '片库暂时没有影片'
            }}
          </p>
        </section>
      </template>
      <div
        class="skeleton"
        v-if="loading && !films.length && !isTransfer"
        role="status"
        aria-label="正在读取片库"
        :class="{ landscape: isHome }"
      >
        <div v-for="n in isHome ? 4 : 9" :key="n"><Play /></div>
      </div>
    </main>
    <dialog
      class="detail"
      ref="modal"
      aria-label="影片详情"
      @close="detail = undefined"
      @click.self="modal?.close()"
    >
      <article v-if="detail">
        <div class="banner" :class="{ compact: !detail.backdrop && !detail.poster }">
          <img
            v-if="detail.backdrop || detail.poster"
            :src="art(detail, true)"
            alt=""
            @error="missing"
          />
          <button aria-label="关闭详情" @click="modal?.close()"><X /></button>
        </div>
        <div class="info">
          <h2>{{ title(detail) }}</h2>
          <p class="meta">{{ detail.year }} {{ detail.genres?.join(' / ') }} {{ detail.original }}</p>
          <div class="actions">
            <button
              v-if="detail.type !== 'Series'"
              class="primary"
              @click="play(detail)"
              :disabled="opening"
            >
              <Play fill="currentColor" />{{ label(detail) }}
            </button>
            <button
              v-if="detail.position && detail.type !== 'Series'"
              :disabled="opening"
              @click="play(detail, true)"
            >
              从头播放
            </button>
            <button @click="toggle(detail)">
              <Heart :fill="detail.favorite ? 'currentColor' : 'none'" />{{
                detail.favorite ? '已收藏' : '收藏'
              }}
            </button>
          </div>
          <p>{{ detail.overview }}</p>
          <div class="facts">
            <span v-if="detail.height">{{ detail.height }}p</span>
            <span v-if="detail.codec">{{ detail.codec.toUpperCase() }}</span>
            <span v-if="detail.size">{{ size(detail.size) }}</span>
            <span v-if="detail.duration">{{ clock(detail.duration) }}</span>
            <span v-if="detail.created">入库 {{ detail.created.slice(0, 10) }}</span>
            <span v-if="detail.lastPlayed">上次观看 {{ detail.lastPlayed.slice(0, 10) }}</span>
          </div>
          <p v-if="detail.cast?.length">主演　{{ detail.cast.join(' · ') }}</p>
          <p v-if="detail.tags?.length">{{ detail.tags.join(' · ') }}</p>
          <button
            v-if="user.admin && detail.type === 'Movie'"
            :disabled="opening"
            @click="removeMovie(detail)"
            class="danger"
          >
            移入回收站
          </button>
          <p v-if="modalError" role="alert">{{ modalError }}</p>
          <button class="episode" v-for="e in episodes" :key="e.id" @click="play(e)">
            <Play />{{ title(e) }}<span>{{ clock(e.position) }}</span>
          </button>
          <button v-if="episodesTotal > episodes.length" @click="loadEpisodes(detail)">更多剧集</button>
        </div>
      </article>
    </dialog>
    <Player
      v-if="playback"
      :playback="playback"
      @exit="
        playback = undefined;
        browse();
      "
    />
  </template>
</template>
