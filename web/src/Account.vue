<script setup lang="ts">
import { onMounted, ref } from 'vue';
import Emblem from './Emblem.vue';
import { defaultSpeed, speeds, subsize, sizes, skip, intervals, captions } from './preferences';
import { ChevronLeft, ChevronRight, UserRound, Tv } from 'lucide-vue-next';
import { api, errorText, size, type User } from './api';
type Member = User & { id: string; tv?: boolean; disabled: boolean; last?: string };
type BinEntry = { id: string; title: string; bytes: number; count: number };
const trashed = ref<BinEntry[]>([]);
async function bin() {
  go('bin');
  trashed.value = await api<BinEntry[]>('trash');
}
async function recycle(e: BinEntry, op: 'restore' | 'purge') {
  if (op === 'purge') {
    if (
      !confirm(
        '将永久删除 ' +
          e.title +
          ' 的 ' +
          e.count +
          ' 个文件，预计释放 ' +
          size(e.bytes) +
          '。无法撤销。',
      )
    )
      return;
    if (prompt('再次输入完整片名确认永久删除\n' + e.title) !== e.title) {
      note.value = '已取消删除';
      return;
    }
  }
  await api('trash/' + e.id + '/' + op, { confirm: e.title });
  await bin();
  note.value = op === 'purge' ? '影片已永久删除' : '已恢复，媒体库正在重新扫描';
}
const props = defineProps<{ user: User }>();
const emit = defineEmits<{ close: []; signedout: []; history: []; logout: [] }>();
const dialog = ref<HTMLDialogElement>(),
  panel = ref('main'),
  members = ref<Member[]>([]);
const busy = ref(false),
  error = ref(''),
  note = ref(''),
  name = ref(''),
  initial = ref(''),
  tv = ref(false);
const current = ref(''),
  next = ref(''),
  repeat = ref('');
function go(p: string) {
  panel.value = p;
  dialog.value?.scrollTo(0, 0);
  current.value = next.value = repeat.value = initial.value = '';
  error.value = '';
  note.value = '';
}
async function run(fn: () => Promise<void>) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  note.value = '';
  try {
    await fn();
  } catch (e) {
    error.value = errorText(e);
  } finally {
    busy.value = false;
  }
}
async function family() {
  go('family');
  members.value = await api<Member[]>('family');
}
async function add() {
  if (!name.value.trim() || initial.value.length < 12) throw Error('请填写名称和至少 12 位密码');
  const m = await api<Member>('family', {
    name: name.value.trim(),
    password: initial.value,
    tv: tv.value,
  });
  members.value.push(m);
  initial.value = '';
  name.value = '';
  note.value = '已创建账号，可用新账号登录';
}
async function change() {
  if (next.value !== repeat.value) throw Error('两次输入的新密码不一致');
  await api('password', { current: current.value, new: next.value });
  emit('signedout');
}
async function toggle(m: Member) {
  const disabled = !m.disabled;
  if (disabled && !window.confirm('暂停 ' + m.name + ' 的登录和播放权限？')) return;
  Object.assign(m, await api<Member>('family/' + m.id, { disabled }));
  if (disabled) m.request = false;
}
async function grant(m: Member) {
  const enabled = !m.request;
  if (enabled && !window.confirm('允许 ' + m.name + ' 手动确认点片并占用家庭磁盘空间？')) return;
  m.request = await api<boolean>('requesters/' + m.id, { enabled });
}
async function scan() {
  await api('scan', {});
  note.value = '扫描已开始，稍后重新打开首页即可查看新片';
}

const symbol = ref('general');
function back() {
  if (panel.value === 'main') dialog.value?.close();
  else {
    go('main');
    symbol.value = 'general';
  }
}
onMounted(() => dialog.value?.showModal());
</script>
<template>
  <dialog ref="dialog" class="profile" aria-label="设置" @close="emit('close')" @cancel.prevent="back">
    <div class="settings-bar">
      <button
        :aria-label="panel === 'main' ? '关闭账号设置' : '返回账号设置'"
        class="icon"
        @click="back"
      >
        <ChevronLeft />
      </button>
      <h1>
        {{
          panel === 'main'
            ? '设置'
            : panel === 'family'
              ? '家庭成员'
              : panel === 'password'
                ? '修改密码'
                : '回收站'
        }}
      </h1>
    </div>
    <article class="settings-layout">
      <aside>
        <Emblem
          :kind="
            panel === 'main'
              ? symbol
              : panel === 'family'
                ? 'family'
                : panel === 'bin'
                  ? 'library'
                  : 'general'
          "
        />
      </aside>
      <div class="settings-body" :key="panel">
        <template v-if="panel === 'main'">
          <section @pointerenter="symbol = 'general'" @focusin="symbol = 'general'">
            <h2>通用</h2>
            <div class="option identity">
              <strong>{{ props.user.name }}</strong
              ><span>{{ user.private ? '独立片库' : user.admin ? '影院管理员' : '家庭账号' }}</span>
            </div>
            <button class="option" @click="go('password')">修改密码<ChevronRight /></button>
            <button class="option" @click="emit('history')">观看记录<ChevronRight /></button>
          </section>
          <section @pointerenter="symbol = 'play'" @focusin="symbol = 'play'">
            <h2>播放</h2>
            <label class="option"
              >播放速度<span>{{ defaultSpeed === 1 ? '标准' : defaultSpeed + ' ×' }}</span
              ><ChevronRight />
              <select v-model.number="defaultSpeed" aria-label="默认播放速度">
                <option v-for="v in speeds" :key="v" :value="v">
                  {{ v === 1 ? '标准' : v + ' ×' }}
                </option>
              </select>
            </label>
            <label class="option"
              >快进 / 快退<span>{{ skip }} 秒</span><ChevronRight />
              <select v-model.number="skip" aria-label="快进快退间隔">
                <option v-for="v in intervals" :key="v" :value="v">{{ v }} 秒</option>
              </select>
            </label>
            <div class="option">播放方式<span>原画优先 · 本机兼容</span></div>
          </section>
          <section @pointerenter="symbol = 'captions'" @focusin="symbol = 'captions'">
            <h2>字幕</h2>
            <label class="option"
              >首选字幕<span>{{ ['关闭', '中文优先', '第一条'][captions] }}</span
              ><ChevronRight />
              <select v-model.number="captions" aria-label="首选字幕">
                <option :value="1">中文优先</option>
                <option :value="2">第一条</option>
                <option :value="0">关闭</option>
              </select>
            </label>
            <label class="option"
              >文字大小<span>{{ subsize === 100 ? '默认' : subsize + '%' }}</span
              ><ChevronRight />
              <select v-model.number="subsize" aria-label="字幕文字大小">
                <option v-for="v in sizes" :key="v" :value="v">
                  {{ v === 100 ? '默认' : v + '%' }}
                </option>
              </select>
            </label>
          </section>
          <section
            v-if="user.admin || user.private"
            @pointerenter="symbol = 'library'"
            @focusin="symbol = 'library'"
          >
            <h2>片库管理</h2>
            <button v-if="user.admin" class="option" @click="run(family)" :disabled="busy">
              管理家庭账号<ChevronRight />
            </button>
            <button v-if="user.admin" class="option" @click="run(bin)" :disabled="busy">
              回收站<ChevronRight />
            </button>
            <button class="option" @click="run(scan)" :disabled="busy">
              重新扫描片库<ChevronRight />
            </button>
          </section>
          <button class="option danger" @click="emit('logout')">退出登录<ChevronRight /></button>
        </template>
        <template v-else-if="panel === 'bin'">
          <p>移到这里的影片不会自动清理。永久删除后才会释放空间。</p>
          <p v-if="!busy && !trashed.length">回收站是空的。</p>
          <div class="member" v-for="e in trashed" :key="e.id">
            <strong>{{ e.title }}</strong
            ><small>{{ e.count }} 个文件 · {{ size(e.bytes) }}</small>
            <div class="row">
              <button @click="run(() => recycle(e, 'restore'))" :disabled="busy">恢复</button>
              <button @click="run(() => recycle(e, 'purge'))" :disabled="busy" style="color: #ffad9c">
                永久删除
              </button>
            </div>
          </div>
        </template>
        <template v-else-if="panel === 'family'">
          <div class="member row" v-for="m in members" :key="m.id">
            <div>
              {{ m.name }}<small>{{ m.admin ? '管理员' : m.disabled ? '已停用' : '可观看' }}</small>
            </div>
            <button
              v-if="!m.admin && !m.tv && !m.disabled"
              :disabled="busy"
              @click="run(() => grant(m))"
            >
              {{ m.request ? '收回点片' : '允许点片' }}
            </button>
            <button v-if="!m.admin" :disabled="busy" @click="run(() => toggle(m))">
              {{ m.disabled ? '重新启用' : '停用' }}
            </button>
          </div>
          <form @submit.prevent="run(add)">
            <h3>添加观看账号</h3>
            <div class="row choices">
              <button type="button" :aria-pressed="!tv" @click="tv = false"><UserRound />家人</button
              ><button type="button" :aria-pressed="tv" @click="tv = true"><Tv />客厅电视</button>
            </div>
            <p>
              独立收藏和续播。默认仅观看。家人可单独授权点片。{{
                tv ? '电视账号同时限制偏好设置。' : ''
              }}
            </p>
            <label
              >名称<input v-model="name" required autocomplete="off" placeholder="中文、字母或数字"
            /></label>
            <label
              >初始密码<input
                v-model="initial"
                required
                type="password"
                autocomplete="new-password"
                minlength="12"
                placeholder="至少 12 位"
            /></label>
            <button class="primary" :disabled="busy">创建账号</button>
          </form>
        </template>
        <form v-else @submit.prevent="run(change)">
          <p>保存后需要重新登录。请妥善保管新密码。</p>
          <label
            >当前密码<input v-model="current" autocomplete="current-password" type="password" required
          /></label>
          <label
            >新密码<input
              v-model="next"
              autocomplete="new-password"
              type="password"
              minlength="12"
              required
              placeholder="至少 12 位"
          /></label>
          <label
            >确认新密码<input
              v-model="repeat"
              autocomplete="new-password"
              type="password"
              minlength="12"
              required
          /></label>
          <button class="primary" :disabled="busy">保存新密码</button>
        </form>
        <p v-if="error" role="alert">{{ error }}</p>
        <p v-if="note" role="status">{{ note }}</p>
      </div>
    </article>
  </dialog>
</template>
<style scoped>
.profile {
  background: var(--bg);
  width: 100%;
  height: 100dvh;
  max-width: none;
  max-height: none;
  color: var(--ink);
  overflow: auto;
  overscroll-behavior: contain;
}
.settings-bar {
  position: sticky;
  top: 0;
  z-index: 3;
  display: flex;
  align-items: center;
  padding: 0 var(--pad);
  height: var(--head);
  background: var(--header);
  backdrop-filter: blur(20px);
}
.settings-bar .icon {
  margin-left: -8px;
}
h1 {
  position: absolute;
  left: 50%;
  transform: translateX(-50%);
  font-size: 21px;
  font-weight: 600;
  color: var(--muted);
}
.settings-layout {
  display: grid;
  grid-template-columns: 44% 56%;
  padding: 12px var(--pad) 90px;
  max-width: 1820px;
  margin: auto;
  gap: 0;
}
aside {
  height: calc(100dvh - var(--head) - 12px);
  position: sticky;
  top: calc(var(--head) + 12px);
  display: grid;
  place-items: center;
  padding-bottom: var(--head);
  padding-right: 8%;
}
.settings-body {
  min-width: 0;
  animation: arrive 0.24s ease;
}
section {
  margin-bottom: clamp(28px, 3.1vw, 50px);
}
h2,
h3 {
  margin-bottom: 12px;
  font-size: 15px;
}
.option {
  position: relative;
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: flex-start;
  gap: 5px;
  line-height: 1.3;
  min-height: clamp(48px, 3.6vw, 60px);
  margin-top: 10px;
  padding: 10px 16px;
  border-radius: 15px;
  font-size: 15px;
  font-weight: 500;
  background: var(--layer);
  transition: var(--motion);
}
.option > span,
small {
  color: var(--muted);
  font-weight: 400;
}
.option > span,
.option > svg:last-child {
  margin-left: auto;
}
.option > svg {
  width: 17px;
  height: 17px;
  color: var(--muted);
}
.option > span + svg:last-of-type {
  margin-left: 0;
}
.option select {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  opacity: 0;
  cursor: pointer;
}
.identity strong {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
}
.identity span {
  white-space: nowrap;
}
.row {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}
small {
  display: block;
  font-size: 13px;
}
.member {
  margin: 8px 0;
  padding: 15px;
  border-radius: 14px;
  background: var(--layer);
  overflow-wrap: anywhere;
}
.member > div:first-child {
  margin-right: auto;
}
.member .row {
  margin-top: 12px;
}
.choices button {
  flex: 1;
}
form label {
  display: block;
  margin-block: 18px;
  color: var(--muted);
}
form input {
  display: block;
  margin-top: 6px;
}
.primary {
  width: 100%;
  margin-bottom: 10px;
}
@media (max-width: 720px) {
  .settings-layout {
    display: block;
    max-width: 560px;
  }
  aside {
    display: none;
  }
  .option {
    font-size: 15px;
  }
  h1 {
    font-size: 18px;
  }
}
</style>
