<script setup lang="ts">
import {ref} from 'vue';
const count = ref<number>(0);
</script>
<template>
  <h1>Vue preview</h1>
  <button @click="count++">Count {{ count }}</button>
</template>
<style scoped>
h1 { color: teal; }
</style>
