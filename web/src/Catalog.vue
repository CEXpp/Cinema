<script setup lang="ts">
import { ref } from 'vue';
import { Search, ArrowLeft, ChevronRight } from 'lucide-vue-next';
import { api, errorText, size } from './api';
type Choice = { identifier: string; title: string; year?: number; license: string };
type Version = { source: string; name: string; format: string; height?: number; size: number };
type Listing = { title: string; license: string; versions: Version[] };
defineProps<{ locked: boolean }>();
const emit = defineEmits<{ select: [source: string, title: string] }>();
const q = ref(''),
  busy = ref(false),
  error = ref(''),
  results = ref<Choice[]>(),
  listing = ref<Listing>(),
  current = ref('');
const featured = [
  ['Sintel', '辛特尔'],
  ['BigBuckBunny_328', '大雄兔'],
  ['ElephantsDream', '大象之梦'],
];
async function load(identifier?: string) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  listing.value = undefined;
  try {
    if (identifier) {
      current.value = identifier;
      listing.value = await api<Listing>('catalog', { identifier });
    } else {
      results.value = undefined;
      results.value = (await api<{ items: Choice[] }>('catalog', { query: q.value.trim() })).items;
    }
  } catch (e) {
    error.value = errorText(e);
  } finally {
    busy.value = false;
  }
}
</script>
<template>
  <div class="catalog">
    <form v-if="!listing" @submit.prevent="load()">
      <label
        >搜索公开授权影片<input
          v-model.trim="q"
          placeholder="试试英文片名，例如 Sintel"
          required
          maxlength="60"
          type="search"
      /></label>
      <button class="primary" :disabled="locked || busy || !q"><Search /> 搜索片源</button>
      <p>搜索词会发给 Internet Archive。仅列出标注 CC0、CC BY 或 CC BY-SA 的条目，请核实原始授权。</p>
    </form>
    <p role="status" v-if="busy">正在读取片源信息…</p>
    <p v-if="error" role="alert">{{ error }}</p>
    <template v-if="listing">
      <button @click="listing = undefined" :disabled="locked"><ArrowLeft />返回片源</button>
      <h2>{{ listing.title }}</h2>
      <p>
        {{ listing.license }} ·
        <a :href="'https://archive.org/details/' + current" target="_blank" rel="noreferrer noopener"
          >查看来源与署名要求 ↗</a
        >
      </p>
      <p>选择版本查看清单。仅下载所选视频，字幕和音轨以实际文件为准。</p>
      <p v-if="!listing.versions.length">没有可直接下载的视频版本。</p>
      <button
        class="choice"
        v-for="v in listing.versions"
        :key="v.name"
        :disabled="locked"
        @click="emit('select', v.source, listing.title)"
      >
        <span
          >{{ v.name
          }}<small
            >{{ v.height ? v.height + 'p' : '分辨率未标注' }} · {{ v.format || '视频' }} ·
            {{ size(v.size) }}</small
          ></span
        ><ChevronRight />
      </button>
    </template>
    <template v-else>
      <div class="feature">
        <button v-for="[id, title] in featured" :key="id" @click="load(id)" :disabled="busy || locked">
          {{ title }}
        </button>
      </div>
      <p v-if="results && !results.length">没有找到匹配的公开授权条目。请换用原片名或其他关键词。</p>
      <button
        v-for="m in results"
        :key="m.identifier"
        class="choice"
        @click="load(m.identifier)"
        :disabled="busy || locked"
      >
        <span
          >{{ m.title
          }}<small>{{ m.year || '年份未知' }} · {{ m.license }} · {{ m.identifier }}</small></span
        ><ChevronRight />
      </button>
    </template>
  </div>
</template>
<style scoped>
.catalog {
  margin-block: 16px 24px;
}
.feature {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin: 12px 0;
}
.choice {
  display: flex;
  width: 100%;
  text-align: left;
  justify-content: space-between;
  margin-top: 8px;
  white-space: normal;
  line-height: 1.55;
  padding: 16px;
}
.choice span,
.catalog h2 {
  overflow-wrap: anywhere;
}
.choice svg {
  flex-shrink: 0;
}
.choice small {
  display: block;
  color: #bbbcc2;
  margin-top: 4px;
}
a {
  color: inherit;
  text-underline-offset: 4px;
}
</style>
