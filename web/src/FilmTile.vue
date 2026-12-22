<script setup lang="ts">
import { Play, Check } from 'lucide-vue-next';
import { type Film, art, title, percent } from './api';
defineProps<{ film: Film; shape?: 'wide' | 'resume' | 'poster' }>();
function failed(e: Event) {
  (e.target as HTMLImageElement).hidden = true;
}
</script>
<template>
  <button class="tile" :class="shape" :title="title(film)">
    <span class="cover">
      <Play class="placeholder" />
      <img
        v-if="film.poster || film.backdrop"
        :src="art(film, !film.poster || shape === 'resume' || shape === 'wide')"
        @error="failed"
        loading="lazy"
        alt=""
      />
      <span v-if="shape === 'resume' && film.duration" class="played"
        ><i :style="{ width: percent(film) + '%' }"></i
      ></span>
      <span v-else-if="film.played" class="watched" aria-label="已看"><Check /></span>
    </span>
    <strong>{{ title(film) }}</strong>
    <small v-if="shape === 'resume' && film.duration"
      >还剩 {{ Math.max(1, Math.ceil((film.duration - film.position) / 60)) }} 分钟</small
    >
    <small v-else>{{ film.year || film.genres?.[0] || ' ' }}</small>
  </button>
</template>
