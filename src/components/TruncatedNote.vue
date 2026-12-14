<script setup lang="ts">
import { useFilesStore } from '@/stores/files'

// The last row of a directory that holds more than the agent lists. Without it the
// tree looks complete, and a file that isn't shown looks as if it didn't exist.
defineProps<{ clientId: string; path: string; depth: number }>()
const files = useFilesStore()
</script>

<template>
  <p
    v-if="files.isTruncated(clientId, path)"
    class="whitespace-normal py-0.5 pr-2 text-xs text-yellow"
    :style="{ paddingLeft: `${24 + depth * 14}px` }"
  >
    there is more in this folder than could be listed
  </p>
</template>
