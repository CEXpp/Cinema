<script setup lang="ts">
import { onMounted, ref } from 'vue';
import { X, UserRound, Tv, ScanLine, LockKeyhole, UsersRound } from 'lucide-vue-next';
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
const emit = defineEmits<{ close: []; signedout: []; history: [] }>();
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
onMounted(() => dialog.value?.showModal());
</script>
<template>
  <dialog ref="dialog" class="profile" @close="emit('close')" @click.self="dialog?.close()">
    <article>
      <div class="row">
        <h2>
          {{
            panel === 'bin'
              ? '回收站'
              : panel === 'family'
                ? '家庭成员'
                : panel === 'password'
                  ? '修改密码'
                  : '我的影院'
          }}
        </h2>
        <button aria-label="关闭账号设置" @click="dialog?.close()"><X /></button>
      </div>
      <template v-if="panel === 'main'">
        <div class="identity">
          <UserRound />
          <div>
            <strong>{{ props.user.name }}</strong
            ><small
              >{{ user.private ? '独立片库' : user.admin ? '影院管理员' : '家庭账号' }} · 原画直放</small
            >
          </div>
        </div>
        <button class="option" @click="emit('history')"><ScanLine />观看记录</button>
        <button class="option" @click="go('password')"><LockKeyhole />修改密码</button>
        <button v-if="user.private" class="option" @click="run(scan)" :disabled="busy">
          <ScanLine />重新扫描片库
        </button>
        <template v-if="user.admin">
          <button class="option" @click="run(family)" :disabled="busy">
            <UsersRound />管理家庭账号
          </button>
          <button class="option" @click="run(bin)" :disabled="busy"><ScanLine />回收站</button>
          <button class="option" @click="run(scan)" :disabled="busy"><ScanLine />重新扫描片库</button>
        </template>
        <p>播放快捷键　空格 / K 暂停　← → 跳转　F 全屏　M 静音</p>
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
          <button v-if="!m.admin && !m.tv && !m.disabled" :disabled="busy" @click="run(() => grant(m))">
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
            独立收藏和续播。默认仅观看。家人可单独授权点片。{{ tv ? '电视账号同时限制偏好设置。' : '' }}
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
      <button v-if="panel !== 'main'" @click="go('main')">返回账号设置</button>
    </article>
  </dialog>
</template>
<style scoped>
.profile {
  max-width: 500px;
  background: #14171e;
}
article {
  padding: 24px 28px;
}
.row,
.identity {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
}
.identity {
  justify-content: start;
  margin-block: 26px;
  padding: 16px;
  background: linear-gradient(120deg, #49322b, #25232c);
  border-radius: 14px;
}
.identity svg {
  width: 32px;
  height: 32px;
  color: var(--accent);
}
small {
  display: block;
  color: var(--muted);
  font-size: 13px;
}
.option {
  width: 100%;
  justify-content: start;
  min-height: 55px;
  border-top: 1px solid var(--line);
  border-radius: 0;
}
p {
  font-size: 14px;
}
h2 {
  font-size: 22px;
}
.member {
  padding: 12px 0;
  border-bottom: 1px solid var(--line);
}
.member button,
.choices button {
  background: #ffffff0a;
}
.choices button {
  flex: 1;
}
.choices [aria-pressed='true'] {
  background: #ffbd7620;
  color: var(--accent);
}
label {
  display: block;
  margin-block: 15px;
  font-size: 14px;
}
input {
  display: block;
  margin-top: 6px;
}
.primary {
  width: 100%;
  margin-bottom: 10px;
}
</style>
