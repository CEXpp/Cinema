<script setup lang="ts">
import { Play, Settings, Captions, LibraryBig, UsersRound } from 'lucide-vue-next';
defineProps<{ kind?: string }>();
</script>
<template>
  <div class="emblem" :data-kind="kind" aria-hidden="true">
    <Transition name="symbol" mode="out-in">
      <component
        :key="kind"
        :is="
          kind === 'library'
            ? LibraryBig
            : kind === 'captions'
              ? Captions
              : kind === 'family'
                ? UsersRound
                : kind === 'general'
                  ? Settings
                  : Play
        "
        :fill="!kind || kind === 'play' ? 'currentColor' : 'none'"
      />
    </Transition>
  </div>
</template>
<style scoped>
.emblem {
  position: relative;
  display: grid;
  place-items: center;
  aspect-ratio: 1;
  width: clamp(128px, 11.4vw, 208px);
  border-radius: 50%;
  color: #f7f6f8ec;
  background:
    radial-gradient(ellipse at 27% 14%, #efe9ff70, transparent 68%),
    linear-gradient(144deg, #aaa6b7 4%, #777282 49%, #464352 80%, #89838f);
  box-shadow:
    inset 2px 4px 8px #fff6,
    inset -6px -9px 18px #dbd7e34d,
    inset 0 0 0 1px #fff5,
    0 24px 50px -24px #01010199;
  transition: filter 0.35s ease;
}
.emblem[data-kind='general'] {
  filter: hue-rotate(-36deg) brightness(1.1);
}
.emblem[data-kind='captions'],
.emblem[data-kind='library'] {
  filter: hue-rotate(-75deg);
}
.emblem::after {
  content: '';
  position: absolute;
  inset: 0;
  border-radius: inherit;
  background: radial-gradient(ellipse at 38% 85%, transparent 55%, #fff1 72%, #fffa 135%);
  box-shadow: inset 0 -1px 3px #fff4;
}
.emblem svg {
  width: 44%;
  height: 44%;
  stroke-width: 1.55;
  filter: drop-shadow(0 5px 7px #130f2159);
}
.emblem svg[fill='currentColor'] {
  width: 34%;
  height: 34%;
  margin-left: 5%;
  stroke-linejoin: round;
  stroke-width: 1.25;
  opacity: 0.83;
}
.symbol-enter-active,
.symbol-leave-active {
  transition: 0.14s ease;
}
.symbol-enter-from,
.symbol-leave-to {
  opacity: 0;
  transform: scale(0.75);
}
@media (max-width: 720px) {
  .emblem {
    width: 85px;
  }
}
</style>
