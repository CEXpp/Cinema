<script setup lang="ts">
import { computed, ref, watch, onMounted, onUnmounted, nextTick } from 'vue';
import {
  ArrowRight,
  Play,
  Heart,
  Film as FilmIcon,
  Home,
  Tv,
  Search,
  LogOut,
  X,
  SlidersHorizontal,
  Check,
  Download,
  Star,
  Clapperboard,
} from 'lucide-vue-next';
import {
  api,
  type User,
  type Film,
  type Playback,
  type Page,
  art,
  title,
  percent,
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
  { id: 'home', name: '首页', icon: Home },
  { id: 'movies', name: '电影', icon: FilmIcon },
  { id: 'series', name: '剧集', icon: Tv },
  { id: 'favorites', name: '收藏', icon: Heart },
];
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
const hero = computed(() => resume.value[0] || films.value[0]);
const inHistory = computed(() => tab.value === 'history');
const isHome = computed(() => tab.value === 'home' && !query.value.trim());
const heading = computed(() =>
  query.value.trim()
    ? '搜索结果'
    : isHome.value
      ? '最近入库'
      : inHistory.value
        ? '已看完'
        : nav.find((n) => n.id === tab.value)?.name,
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
  if (!user.value || tab.value === 'transfer') return;
  const token = ++seq;
  loading.value = true;
  error.value = '';
  const params = new URLSearchParams({
    kind: tab.value,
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
    total.value = p.total;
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
  sort.value = 'recent';
  year.value = '';
  watched.value = '';
}
watch([tab, query, genre, sort, watched, year], () => {
  ++seq;
  clearTimeout(timer);
  films.value = [];
  total.value = 0;
  error.value = '';
  timer = window.setTimeout(() => browse(), query.value ? 240 : 0);
});
function go(id: string) {
  filterOpen.value = false;
  clearFilters();
  profile.value = false;
  tab.value = id;
  query.value = '';
  window.scrollTo(0, 0);
}
async function signin() {
  waiting.value = true;
  error.value = '';
  try {
    user.value = await api<User>('session', { username: login.value, password: password.value });
    password.value = '';
    await browse();
  } catch (e) {
    error.value = errorText(e);
  } finally {
    waiting.value = false;
  }
}
function reset() {
  seq++;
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
});
async function loadEpisodes(f: Film) {
  const page = await api<Page>('items?kind=episodes&parent=' + f.id + '&start=' + episodes.value.length);
  if (detail.value?.id === f.id) {
    episodes.value.push(...page.items);
    episodesTotal.value = page.total;
  }
}
async function show(f: Film) {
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
  <div v-if="!user" class="entry">
    <div class="horizon" aria-hidden="true">
      <div class="sun"></div>
      <i></i><i></i><i></i>
    </div>
    <div class="wordmark"><span class="brand"></span>CINEMA</div>
    <div class="entry-copy">
      <span class="overline">PRIVATE SCREENING</span>
      <h1>今晚，看点什么？</h1>
    </div>
    <form @submit.prevent="signin" class="signin">
      <h2>{{ privateMode ? '登录独立片库' : '登录家庭影院' }}</h2>
      <p>
        {{ privateMode ? '请使用独立片库的专用账号。' : '使用你的 Jellyfin 账号，继续上次的观看。' }}
      </p>
      <label
        >账号<input
          v-model.trim="login"
          name="username"
          required
          autocomplete="username"
          placeholder="输入用户名"
      /></label>
      <label
        >密码<input
          v-model="password"
          name="password"
          type="password"
          autocomplete="current-password"
          placeholder="输入密码"
      /></label>
      <p v-if="error" role="alert">{{ error }}</p>
      <button class="primary" :disabled="waiting">
        {{ waiting ? '正在连接…' : '进入影院' }} <ArrowRight />
      </button>
    </form>
  </div>
  <template v-else>
    <header>
      <button class="wordmark" aria-label="影院首页" @click="go('home')">
        <span class="brand"></span>CINEMA
      </button>
      <nav aria-label="主导航">
        <button
          v-for="n in nav"
          :key="n.id"
          :aria-current="tab === n.id ? 'page' : undefined"
          @click="go(n.id)"
        >
          <component :is="n.icon" />{{ n.name }}
        </button>
        <button
          v-if="user.request"
          :aria-current="tab === 'transfer' ? 'page' : undefined"
          @click="go('transfer')"
        >
          <Download />点片
        </button>
      </nav>
      <label class="search"
        ><Search /><input
          v-model="query"
          type="search"
          aria-label="搜索片库"
          :placeholder="user.private ? '搜索片名或编号' : '搜索片库'"
          @focus="tab === 'transfer' && go('home')"
      /></label>
      <div class="userActions">
        <button
          class="account"
          :title="user.name + ' · 我的影院'"
          aria-label="账号设置"
          @click="profile = true"
        >
          <span>{{ user.name.slice(0, 1) }}</span>
        </button>
        <button class="signout" title="退出登录" aria-label="退出登录" @click="logout">
          <LogOut />
        </button>
      </div>
    </header>
    <Account
      v-if="profile"
      :user="user"
      @close="profile = false"
      @signedout="reset"
      @history="go('history')"
    />
    <main>
      <div v-if="error" class="notice" role="alert">
        {{ error }} <button @click="browse()">重试</button>
      </div>
      <Transfers v-if="tab === 'transfer' && user.request" :admin="user.admin" @play="openPlayback" />
      <template v-else>
        <section v-if="isHome && hero" class="hero" :key="hero.id">
          <img v-if="hero.backdrop || hero.poster" :src="art(hero, true)" alt="" @error="missing" />
          <div class="copy">
            <span class="overline">{{ hero.position ? '继续观看' : '今日放映' }}</span>
            <h1>{{ hero.series || hero.title }}</h1>
            <div class="meta">
              <b v-if="hero.rating"><Star />{{ hero.rating.toFixed(1) }}</b> {{ hero.year }}
              <span>{{ hero.genres?.slice(0, 3).join(' / ') }}</span
              ><span v-if="hero.duration">{{ Math.round(hero.duration / 60) }} 分钟</span>
            </div>
            <p>{{ hero.series ? title(hero) : hero.overview }}</p>
            <div class="actions">
              <button class="primary" :disabled="opening" @click="play(hero)">
                <Play fill="currentColor" />{{ label(hero) }}
              </button>
              <button @click="show(hero)">详情</button>
              <button
                :aria-label="hero.favorite ? '取消收藏' : '收藏'"
                :aria-pressed="hero.favorite"
                @click="toggle(hero)"
              >
                <Heart :fill="hero.favorite ? 'currentColor' : 'none'" />
              </button>
            </div>
          </div>
        </section>
        <section v-if="(isHome || inHistory) && resume.length" class="shelf">
          <div class="section-head">
            <h2>继续观看</h2>
            <button v-if="!inHistory" @click="go('history')">观看记录 <ArrowRight /></button>
          </div>
          <div class="strip">
            <button class="tile wide" v-for="f in resume" :key="f.id" @click="play(f)">
              <span class="cover"
                ><Clapperboard /><img
                  v-if="f.backdrop || f.poster"
                  :src="art(f, true)"
                  alt=""
                  loading="lazy"
                  @error="missing" /><small>{{ clock(f.position) }}</small
                ><i :style="{ width: percent(f) + '%' }"></i
              ></span>
              <strong>{{ title(f) }}</strong>
            </button>
          </div>
        </section>
        <section v-if="isHome && nextEpisodes.length" class="shelf" aria-label="接着追剧">
          <div class="section-head">
            <h2>接着追剧</h2>
            <button @click="go('series')">全部剧集 <ArrowRight /></button>
          </div>
          <div class="strip">
            <button
              class="tile wide"
              v-for="episode in nextEpisodes"
              :key="episode.id"
              @click="play(episode)"
            >
              <span class="cover">
                <Clapperboard /><img
                  v-if="episode.backdrop || episode.poster"
                  :src="art(episode, true)"
                  alt=""
                  loading="lazy"
                  @error="missing"
                />
                <small>下一集</small>
              </span>
              <strong>{{ title(episode) }}</strong>
            </button>
          </div>
        </section>
        <section class="shelf">
          <div class="section-head">
            <h2>
              {{ heading }}<span v-if="total">{{ total }}</span>
            </h2>
            <button
              v-if="!isHome && !inHistory"
              :aria-expanded="filterOpen"
              @click="filterOpen = !filterOpen"
            >
              <SlidersHorizontal /> 筛选与排序
              {{ genre || year || watched || sort !== 'recent' ? '· 已启用' : '' }}
            </button>
            <button v-if="inHistory" @click="go('home')">返回首页</button>
          </div>
          <div v-if="!isHome && !inHistory && filterOpen" class="filters">
            <select v-model="sort" aria-label="排序">
              <option value="recent">最近入库</option>
              <option value="popular">播放次数</option>
              <option value="rating">评分优先</option>
              <option value="year">上映年份</option>
              <option value="duration">片长优先</option>
              <option value="title">按名称排序</option>
            </select>
            <select v-model="genre" aria-label="类型">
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
            <button class="tile" v-for="f in films" :key="f.id" @click="show(f)">
              <span class="cover"
                ><Clapperboard /><img
                  v-if="f.poster"
                  :src="art(f)"
                  alt=""
                  loading="lazy"
                  @error="missing"
                />
                <small v-if="f.played"><Check /> 已看</small
                ><small v-else-if="f.rating"><Star />{{ f.rating.toFixed(1) }}</small>
                <i v-if="f.position" :style="{ width: percent(f) + '%' }"></i>
              </span>
              <strong>{{ title(f) }}</strong
              ><span>{{ [f.year, f.genres?.[0]].filter(Boolean).join(' · ') }}</span>
            </button>
          </div>
          <button
            class="more"
            v-if="!loading && films.length && films.length < total"
            @click="browse(true)"
          >
            加载更多
          </button>
          <p v-if="loading" role="status">正在读取片库…</p>
          <p v-else-if="!films.length && !error">
            {{
              query
                ? '没有匹配的影片'
                : inHistory
                  ? '看完的影片会显示在这里。'
                  : genre || year || watched
                    ? '没有符合条件的影片，请调整筛选条件。'
                    : tab === 'favorites'
                      ? '在影片详情页点亮爱心，即可收藏。'
                      : '这里还没有影片，请检查媒体库和账号权限。'
            }}
          </p>
        </section>
      </template>
    </main>
    <dialog ref="modal" @close="detail = undefined" @click.self="modal?.close()">
      <article v-if="detail">
        <div class="banner">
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
            style="color: #ffb7aa; font-size: 14px"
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
<style scoped>
.userActions,
.section-head,
.filters,
.facts {
  display: flex;
  align-items: center;
}
.userActions {
  flex-shrink: 0;
  gap: 0;
}
.signout,
.section-head button {
  color: var(--muted);
}
.section-head {
  justify-content: space-between;
  gap: 12px;
}
.section-head button {
  font-size: 14px;
}
.filters {
  gap: 10px;
  flex-wrap: wrap;
  margin: 14px 0 24px;
}
.filters select {
  flex: 1 1 135px;
  width: auto;
  max-width: 220px;
}
.facts {
  gap: 8px 14px;
  flex-wrap: wrap;
  color: var(--accent);
  font-size: 14px;
}
@media (max-width: 820px) {
  .signout {
    padding: 0;
    min-width: 30px;
  }
  .signout svg {
    width: 16px;
  }
  .userActions {
    gap: 2px;
  }
  .filters select {
    max-width: none;
  }
}
</style>
