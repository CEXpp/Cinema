<script setup lang="ts">
import { ref, onMounted, onUnmounted } from 'vue';
import { ChevronLeft, ChevronRight } from 'lucide-vue-next';

defineProps<{ heading: string; more?: string }>();
defineEmits<{ more: [] }>();
const rail = ref<HTMLElement>();
const prev = ref(false),
  next = ref(false);
function measure() {
  const el = rail.value;
  if (!el) return;
  prev.value = el.scrollLeft > 2;
  next.value = el.scrollWidth - el.scrollLeft > el.clientWidth + 2;
}
function page(dir: number) {
  const el = rail.value;
  if (!el) return;
  const step =
    el.children[1] instanceof HTMLElement && el.firstElementChild instanceof HTMLElement
      ? el.children[1].offsetLeft - el.firstElementChild.offsetLeft
      : el.clientWidth;
  el.scrollBy({
    left: dir * Math.max(1, Math.floor((el.clientWidth - 64) / step)) * step,
    behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth',
  });
}
const observer = new ResizeObserver(measure);
const items = new MutationObserver(measure);
onMounted(() => {
  observer.observe(rail.value!);
  items.observe(rail.value!, { childList: true });
  measure();
});
onUnmounted(() => {
  observer.disconnect();
  items.disconnect();
});
</script>
<template>
  <section class="shelf" :aria-label="heading">
    <div class="section-head">
      <h2>{{ heading }}</h2>
      <button class="link" v-if="more" @click="$emit('more')">{{ more }}</button>
    </div>
    <div class="rail">
      <div class="strip" ref="rail" @scroll.passive="measure"><slot /></div>
      <button v-if="prev" class="rail-arrow prev" :aria-label="heading + '上一页'" @click="page(-1)">
        <ChevronLeft />
      </button>
      <button v-if="next" class="rail-arrow next" :aria-label="heading + '下一页'" @click="page(1)">
        <ChevronRight />
      </button>
    </div>
  </section>
</template>
