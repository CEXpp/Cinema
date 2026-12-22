<script setup lang="ts">
import { ref, onMounted, computed } from 'vue';
import {
  Clapperboard,
  Orbit,
  Laugh,
  Drama,
  Compass,
  Heart,
  Ghost,
  Swords,
  Aperture,
  Mountain,
  Music,
  Film as Reel,
  Sparkles,
  Telescope,
  Leaf,
  Tv,
  CalendarDays,
  History,
} from 'lucide-vue-next';
import { api, type Film, type Page } from './api';
import Shelf from './Shelf.vue';
import FilmTile from './FilmTile.vue';
import type { Collection } from './library';

const props = defineProps<{
  films: Film[];
  resume: Film[];
  next: Film[];
  genres: string[];
  total: number;
}>();
const emit = defineEmits<{ show: [film: Film]; play: [film: Film]; visit: [collection: Collection] }>();
const studios = ref<{ name: string; id: string }[]>([]);
const movies = ref<Film[]>([]),
  shows = ref<Film[]>([]);
const recent = computed(() =>
  props.films.filter((f) => !props.resume.some((r) => r.id === f.id)).slice(0, 14),
);
const categories = computed<Collection[]>(() => [
  { label: '电影', icon: Reel, tab: 'movies' },
  { label: '剧集', icon: Tv, tab: 'series' },
  ...props.genres.map((genre, i) => ({ label: genre, icon: iconFor(genre, i), genre })),
  { label: '最近入库', icon: CalendarDays, sort: 'recent' },
  { label: '观看记录', icon: History, tab: 'history' },
  { label: '我的收藏', icon: Heart, tab: 'favorites' },
]);
function iconFor(genre: string, index: number) {
  const matches: [RegExp, typeof Reel][] = [
    [/科幻|Sci-Fi/i, Orbit],
    [/动画|卡通|Animation/i, Sparkles],
    [/喜剧|Comedy/i, Laugh],
    [/剧情|Drama/i, Drama],
    [/冒险|Adventure/i, Compass],
    [/爱情|Romance/i, Heart],
    [/动作|Action/i, Swords],
    [/恐怖|Horror/i, Ghost],
    [/音乐|Music/i, Music],
    [/旅行|风景/, Mountain],
    [/自然|动物/, Leaf],
    [/短片/, Clapperboard],
  ];
  return (
    matches.find(([test]) => test.test(genre))?.[1] ||
    [Aperture, Mountain, Orbit, Telescope, Clapperboard][index % 5]
  );
}
onMounted(async () => {
  api<{ name: string; id: string }[]>('studios')
    .then((v) => (studios.value = v))
    .catch(() => {});
  if (props.total <= props.films.length && props.total < 5) return;
  for (const kind of ['movies', 'series']) {
    const dest = kind === 'movies' ? movies : shows;
    const data = await api<Page>('items?kind=' + kind + '&sort=popular&limit=14').catch(() => null);
    if (data?.items.length) {
      const visible = [...recent.value, ...props.resume];
      dest.value = data.items.filter((item) => !visible.some((f) => f.id === item.id));
    }
  }
});
</script>
<template>
  <Shelf
    v-if="resume.length"
    heading="继续观看"
    :more="resume.length > 4 ? '观看记录' : ''"
    @more="emit('visit', { tab: 'history', label: '观看记录' })"
  >
    <FilmTile v-for="f in resume" :key="f.id" :film="f" shape="resume" @click="emit('play', f)" />
  </Shelf>
  <Shelf
    v-if="next.length"
    heading="接着追剧"
    more="全部剧集"
    @more="emit('visit', { tab: 'series', label: '剧集' })"
  >
    <FilmTile v-for="f in next" :key="f.id" :film="f" shape="wide" @click="emit('play', f)" />
  </Shelf>
  <Shelf heading="分类">
    <button
      v-for="(group, i) in categories"
      :key="i"
      class="category glass"
      :style="{ '--tone': [203, 253, 174, 31, 329, 222, 144, 273][i % 8] }"
      @click="emit('visit', group)"
    >
      <component :is="group.icon" aria-hidden="true" /><span>{{ group.label }}</span>
    </button>
  </Shelf>
  <Shelf v-if="studios.length" heading="制片厂">
    <button
      v-for="(s, i) in studios"
      :key="s.id"
      class="studio glass"
      :title="s.name"
      :style="{ '--tone': [340, 201, 179, 43, 233, 269][i % 6] }"
      @click="emit('visit', { label: s.name, studio: s.id })"
    >
      <span>{{ s.name }}</span>
    </button>
  </Shelf>
  <Shelf
    v-if="movies.length"
    heading="热门电影"
    more="更多"
    @more="emit('visit', { tab: 'movies', sort: 'popular', label: '热门电影' })"
  >
    <FilmTile v-for="f in movies" :key="f.id" :film="f" shape="wide" @click="emit('show', f)" />
  </Shelf>
  <Shelf
    v-if="shows.length"
    heading="热门剧集"
    more="更多"
    @more="emit('visit', { tab: 'series', sort: 'popular', label: '热门剧集' })"
  >
    <FilmTile v-for="f in shows" :key="f.id" :film="f" shape="wide" @click="emit('show', f)" />
  </Shelf>
  <Shelf
    v-if="recent.length"
    heading="最近入库"
    more="更多"
    @more="emit('visit', { label: '最近入库' })"
  >
    <FilmTile v-for="f in recent" :key="f.id" :film="f" shape="wide" @click="emit('show', f)" />
  </Shelf>
</template>
