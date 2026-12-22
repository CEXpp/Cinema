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
  Plus,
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
  errorText,
} from './api';
import Player from './Player.vue';
import Transfers from './Transfers.vue';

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
const tab = ref('home'),
  query = ref(''),
  films = ref<Film[]>([]),
  resume = ref<Film[]>([]),
  total = ref(0);
const hero = computed(() => resume.value[0] || films.value[0]);
const isHome = computed(() => tab.value === 'home' && !query.value.trim());
const heading = computed(() =>
  query.value.trim()
    ? '搜索结果'
    : isHome.value
      ? '最近入库'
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
async function browse(more = false) {
  if (!user.value || tab.value === 'transfer') return;
  const token = ++seq;
  loading.value = true;
  error.value = '';
  const params = new URLSearchParams({
    kind: tab.value,
    q: query.value.trim(),
    start: String(more ? films.value.length : 0),
  });
  try {
    const [p, r] = await Promise.all([
      api<Page>('items?' + params),
      isHome.value && !more ? api<Page>('items?kind=resume') : null,
    ]);
    if (token !== seq) return;
    films.value = more ? films.value.concat(p.items) : p.items;
    if (r) resume.value = r.items;
    total.value = p.total;
  } catch (e) {
    if (token === seq) error.value = errorText(e);
  } finally {
    if (token === seq) loading.value = false;
  }
}
watch([tab, query], () => {
  ++seq;
  clearTimeout(timer);
  films.value = [];
  total.value = 0;
  error.value = '';
  timer = window.setTimeout(() => browse(), query.value ? 240 : 0);
});
function go(id: string) {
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
  user.value = undefined;
  detail.value = undefined;
  playback.value = undefined;
  resume.value = [];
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
  try {
    user.value = await api<User>('session');
    await browse();
  } catch {
    reset();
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
async function play(f: Film) {
  if (f.type === 'Series') return show(f);
  if (opening.value) return;
  opening.value = true;
  modalError.value = '';
  error.value = '';
  try {
    const data = await api<Playback>('play/' + f.id, {});
    modal.value?.close();
    playback.value = data;
  } catch (e) {
    if (modal.value?.open) modalError.value = errorText(e);
    else error.value = errorText(e);
  } finally {
    opening.value = false;
  }
}
async function toggle(f: Film) {
  try {
    const val = await api<boolean>('favorites/' + f.id, !f.favorite);
    for (const entry of [...films.value, ...resume.value, f])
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
      <h2>登录家庭影院</h2>
      <p>使用你的 Jellyfin 账号，继续上次的观看。</p>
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
          v-if="user.admin"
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
          placeholder="搜索片库"
          @focus="tab === 'transfer' && go('home')"
      /></label>
      <button class="account" :title="user.name + ' · 退出登录'" aria-label="退出登录" @click="logout">
        <span>{{ user.name.slice(0, 1) }}</span
        ><LogOut />
      </button>
    </header>
    <main>
      <div v-if="error" class="notice" role="alert">
        {{ error }} <button @click="browse()">重试</button>
      </div>
      <Transfers v-if="tab === 'transfer' && user.admin" />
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
        <section v-if="isHome && resume.length" class="shelf">
          <h2>继续观看</h2>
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
        <section class="shelf">
          <h2>
            {{ heading }} <span v-if="total">{{ total }}</span>
          </h2>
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
            <button @click="toggle(detail)">
              <Heart :fill="detail.favorite ? 'currentColor' : 'none'" />{{
                detail.favorite ? '已收藏' : '收藏'
              }}
            </button>
          </div>
          <p>{{ detail.overview }}</p>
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
