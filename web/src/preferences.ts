import { ref, watch } from 'vue';

function preference(name: string, values: number[], fallback: number) {
  const key = 'cinema.' + name;
  const state = ref(fallback);
  try {
    const stored = localStorage.getItem(key);
    if (stored != null && values.includes(Number(stored))) state.value = Number(stored);
  } catch {
    /* Private windows may not have persistent storage. */
  }
  watch(state, (n) => {
    try {
      localStorage.setItem(key, String(n));
    } catch {
      /* Still works for this session. */
    }
  });
  return state;
}
export const sizes = Array.from({ length: 22 }, (_, i) => 70 + i * 5);
export const speeds = [0.75, 1, 1.25, 1.5, 2];
export const intervals = [5, 10, 15, 30, 60];
export const defaultSpeed = preference('speed', speeds, 1);
export const skip = preference('skip', intervals, 10);
export const subsize = preference('subtitle-size', sizes, 100);
export const captions = preference('captions', [0, 1, 2], 1);
