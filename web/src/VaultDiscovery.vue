<script setup lang="ts">
import { computed, nextTick, onMounted, ref } from 'vue';
import { ArrowLeft, Clapperboard, ExternalLink, Search, X } from 'lucide-vue-next';
import { api, clock, errorText, size } from './api';

const props = defineProps<{ locked: boolean; problem: string; prefix: 'vault' | 'discovery' }>();
const emit = defineEmits<{ clear: []; select: [source: string, title: string] }>();
type Person = { id: string; name: string };
type Scene = {
  id: string; title: string; studio: string; date: string; code: string; duration: number;
  cast: Person[]; tags: string[]; cover: boolean; links: string[]; overview: string;
};
type Release = { title: string; source: string; hash: string; seeds: number | null; size: number };
const items = ref<Scene[]>([]), people = ref<Person[]>([]), creator = ref<Person>();
const scene = ref<Scene>(), direct = ref(false), term = ref(''), sort = ref('CREATED_AT');
const page = ref(1), total = ref(0), loading = ref(false), error = ref('');
const keywords = ref(''), hits = ref<Release[]>([]), unavailable = ref<string[]>([]);
const searched = ref(false), searching = ref(false);
const modes = [['CREATED_AT','最近收录'], ['DATE','最新发布'], ['TRENDING','热门']];
const host = (url: string) => new URL(url).hostname.replace(/^www\./, '');
const poster = (s: Scene) => '/api/' + props.prefix + '/cover/' + s.id;
const name = (s: Scene) => s.title || s.code || s.studio || '未命名作品';
let query = '', scroll = 0;
async function browse(more = false) {
  if (loading.value) return;
  error.value = '';
  loading.value = true;
  if (!more) {
    query = term.value.trim();
    items.value = []; people.value = []; total.value = 0;
  }
  const next = more ? page.value + 1 : 1;
  try {
    const data = await api<{ items: Scene[]; people: Person[]; total: number }>(props.prefix + '/scenes', {
      term: query, sort: sort.value, page: next, performer: creator.value?.id,
    });
    page.value = next;
    total.value = data.total;
    if (!more) people.value = data.people;
    const prior = new Set(items.value.map(s => s.id));
    items.value.push(...data.items.filter(s => !prior.has(s.id)));
  } catch (e) { error.value = errorText(e); }
  finally { loading.value = false; }
}
function filter(person?: Person) {
  if (creator.value || person) term.value = '';
  creator.value = person;
  change();
  browse();
}
function change(s?: Scene, standalone = false) {
  if (s) scroll = window.scrollY;
  const back = !!scene.value && !s && !standalone;
  scene.value = s; direct.value = standalone;
  hits.value = []; unavailable.value = []; error.value = ''; searched.value = false;
  keywords.value = s ? suggestion(s) : '';
  emit('clear');
  nextTick(() => window.scrollTo(0, back ? scroll : 0));
}
function suggestion(s: Scene) {
  const fc = s.links.join(' ').match(/contents\.fc2\.com\/article\/(\d{5,})/i);
  if (fc) return fc[1];
  if (s.code && s.code.length >= 3) return s.code;
  const person = s.cast[0]?.name || s.studio.split(' (')[0] || '';
  return [...new Set([person, s.title].filter(Boolean))].join(' ').slice(0, 80);
}
async function search() {
  if (searching.value) return;
  hits.value = []; unavailable.value = []; searched.value = false;
  error.value = ''; searching.value = true; emit('clear');
  try {
    const data = await api<{ items: Release[]; unavailable: string[] }>(props.prefix + '/search', { term: keywords.value });
    hits.value = data.items; unavailable.value = data.unavailable; searched.value = true;
  } catch (e) { error.value = errorText(e); }
  finally { searching.value = false; }
}
function match(title: string) {
  if (/合集|全集|まとめ|\b(pack|collection|compilation|dump)\b/i.test(title)) return '疑似合集';
  if (!scene.value) return '候选';
  const code = suggestion(scene.value);
  if (/^\d{5,}$/.test(code) && title.split(/\D+/).includes(code)) return '编号相同';
  const norm = (v: string) => v.toLowerCase().replace(/[^\p{L}\p{N}]/gu,'');
  const text = norm(title), original = norm(scene.value.title);
  if (scene.value.code && norm(scene.value.code).length >= 5 && text.includes(norm(scene.value.code))) return '编号相似';
  if (original.length >= 5 && text.includes(original)) return '标题相似';
  return '待核对';
}
const ranked = computed(() => hits.value.map(r => ({...r, label:match(r.title)}))
  .sort((a,b) => ['编号相同','编号相似','标题相似','待核对','疑似合集'].indexOf(a.label) -
    ['编号相同','编号相似','标题相似','待核对','疑似合集'].indexOf(b.label)));
onMounted(() => browse());
</script>
<template>
  <section class="vault" aria-label="发现">
    <div class="tools" v-if="!scene">
      <div class="switch">
        <button :disabled="searching || locked" :aria-pressed="!direct" @click="change()">FansDB 选片</button>
        <button :disabled="loading || locked" :aria-pressed="direct" @click="change(undefined,true)">资源搜索</button>
      </div>
      <form v-if="!direct" @submit.prevent="filter()">
        <input type="search" v-model="term" :disabled="loading" maxlength="70" placeholder="搜索片名或创作者" aria-label="搜索 FansDB" />
        <button class="primary" :disabled="loading"><Search/>搜索</button>
      </form>
    </div>
    <template v-if="!scene && !direct">
      <div class="bar">
        <button v-for="[id,label] in modes" :key="id" :aria-pressed="sort === id" :disabled="loading" @click="sort=id; browse()">{{ label }}</button>
        <button v-if="creator" :disabled="loading" @click="filter()">{{ creator.name }} <X/></button>
        <small v-if="total">{{ total.toLocaleString() }} 部</small>
      </div>
      <div class="people" v-if="people.length">
        <span>创作者</span><button v-for="p in people" :key="p.id" :disabled="loading" @click="filter(p)">{{ p.name }}</button>
      </div>
      <div class="wall">
        <button class="card" v-for="s in items" :key="s.id" @click="change(s)" :disabled="loading">
          <span class="photo"><Clapperboard/>
            <img v-if="s.cover" :src="poster(s)" alt="" loading="lazy" @error="s.cover=false"/>
            <small v-if="s.duration">{{ clock(s.duration) }}</small>
          </span>
          <strong>{{ name(s) }}</strong>
          <span class="by">{{ s.cast[0]?.name || s.studio }} {{ s.date }}</span>
        </button>
      </div>
      <div class="foot">
        <p v-if="loading" role="status">正在读取 FansDB…</p>
        <button v-else-if="error" @click="browse(!!items.length)">重试</button>
        <button v-else-if="page * 24 < total" @click="browse(true)">加载更多</button>
        <p v-else-if="!items.length">没有匹配的作品，试试其他片名或创作者。</p>
      </div>
    </template>
    <template v-else>
      <button v-if="scene" :disabled="locked || searching" @click="change()"><ArrowLeft/>返回选片</button>
      <div v-if="scene" class="info">
        <img v-if="scene.cover" :src="poster(scene)" alt="" @error="scene.cover=false"/>
        <div>
          <h2>{{ name(scene) }}</h2>
          <p>{{ [scene.studio,scene.code,scene.date,scene.duration ? clock(scene.duration) : ''].filter(Boolean).join(' · ') }}</p>
          <div class="people" v-if="scene.cast.length">
            <button v-for="p in scene.cast" :key="p.id" :disabled="locked || searching" @click="filter(p)">{{ p.name }}</button>
          </div>
          <p>{{ scene.overview }}</p><p>{{ scene.tags.join(' · ') }}</p>
          <div class="people" v-if="scene.links.length">
            <a v-for="link in scene.links" :key="link" :href="link" target="_blank" rel="noopener noreferrer">原站 · {{ host(link) }} <ExternalLink/></a>
          </div>
        </div>
      </div>
      <form class="lookup" @submit.prevent="search">
        <input type="search" v-model.trim="keywords" :disabled="locked || searching" required minlength="2" maxlength="100" aria-label="搜索免费索引" placeholder="片名、编号或创作者" />
        <button class="primary" :disabled="locked || searching"><Search/>{{ searching ? '搜索中…' : '查找资源' }}</button>
      </form>
      <p>搜索词仅在点击查找时发送至 Knaben 和 Sukebei。索引免费，原站可能收费。请核实授权后逐片预览。</p>
      <p v-if="unavailable.length" role="status">{{ unavailable.join('、') }} 暂不可用，仅显示其他来源。</p>
      <p v-if="searched && !hits.length">没有找到候选。可以缩短关键词或只输入作品编号。</p>
      <p v-if="locked" role="status">正在核对文件清单，尚未下载…</p>
      <p v-if="problem" role="alert">{{ problem }}</p>
      <div class="release" v-for="r in ranked" :key="r.hash">
        <div><strong>{{ r.title }}</strong>
          <p>{{ r.label }} · {{ r.source }} · {{ r.size ? size(r.size) : '大小未知' }} · {{ r.seeds ?? '未知' }} 做种</p>
        </div>
        <button :disabled="locked" @click="emit('select', 'btih:' + r.hash, scene ? name(scene) : r.title)">预览文件</button>
      </div>
    </template>
    <p v-if="error" role="alert">{{ error }}</p>
  </section>
</template>
<style scoped>
.vault { margin: 20px 0 38px; overflow-wrap:anywhere }
.tools,.switch,.bar,.people,.release,.info,form {display:flex;align-items:center;gap:10px}
.tools,.release {justify-content:space-between}
.tools,.bar,.people {flex-wrap:wrap}
.switch {padding:4px;background:#0003;border-radius:28px;gap:3px}
.switch button,.bar button {background:none;color:var(--muted);border-radius:24px}
button[aria-pressed=true] {background:var(--selected);box-shadow:var(--rim);color:var(--ink)}
form {flex:1;max-width:620px;min-width:min(100%,310px)}
form input[type=search] {margin:0!important;min-width:0;flex:1}
.bar {margin:18px 0;gap:3px}
.bar small {margin-left:auto;color:var(--muted)}
.people {margin:14px 0}
.people button,.people a {border-radius:22px;font-size:14px;color:var(--accent)}
.people svg {width:14px;vertical-align:middle}
.wall {display:grid;grid-template-columns:repeat(auto-fill,minmax(min(235px,100%),1fr));gap:26px 18px}
.card {display:block;text-align:left;min-width:0;padding:0;background:none;border-radius:var(--radius)}
.photo {position:relative;display:grid;place-items:center;aspect-ratio:16/10;background:linear-gradient(135deg,#263f49,#18262e);border-radius:var(--radius);overflow:hidden;color:var(--muted)}
.photo img {position:absolute;width:100%;height:100%;object-fit:cover;transition:transform .25s}
.card:hover img {transform:scale(1.04)}
.photo small {position:absolute;bottom:8px;right:8px;padding:2px 7px;border-radius:7px;color:white;background:#061219db}
.card strong,.by {display:block;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;margin-top:8px}
.by {margin-top:3px;font-size:13px;color:var(--muted)}
.info {align-items:flex-start;gap:26px;margin:24px 0}
.info img {width:min(38%,510px);max-height:420px;object-fit:contain;border-radius:var(--radius);background:var(--layer)}
.info h2 {margin-bottom:6px}
.info p {margin-top:8px}
.lookup {margin-block:22px 10px}
.release {border-top:1px solid var(--line);padding:16px 0}
.release button {flex-shrink:0}
.foot {text-align:center;margin-top:28px}
[role=alert] {color:#ffbaa9;margin:12px 0}
@media(max-width:680px){
  .wall {grid-template-columns:repeat(2,minmax(0,1fr));gap:18px 12px}
  .info {flex-direction:column;gap:14px}
  .info img {width:100%;max-height:300px}
  .bar button,.lookup button,.release button {padding-inline:10px;font-size:14px}
  .tools form {max-width:100%;flex-basis:100%}
  .bar small {display:none}
}
</style>
