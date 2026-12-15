<script setup lang="ts">
import { FolderOpen, ListFilter, RefreshCw } from "@lucide/vue";
import SelectMenu from "./SelectMenu.vue";
import type { DesktopApp } from "../composables/useDesktopApp";
import { formatBytes } from "../format";

defineProps<{ app: DesktopApp }>();
</script>

<template>
  <section class="page">
    <header class="page-head">
      <div><p class="eyebrow">LOGS</p><h1>日志</h1></div>
      <div class="head-actions">
        <div v-if="app.logMode === 'runtime'" class="filter-control" title="筛选日志级别">
          <ListFilter :size="15" />
          <SelectMenu
            v-model="app.logFilter"
            :options="app.logLevelOptions"
            aria-label="日志级别"
          />
        </div>
        <button class="secondary" @click="app.showLogsFolder"><FolderOpen :size="15" />打开日志目录</button>
        <button class="secondary" @click="app.logMode === 'runtime' ? app.loadLogs() : app.loadHttpTraces()">
          <RefreshCw :size="15" />刷新
        </button>
      </div>
    </header>

    <div class="segmented">
      <button :class="{ active: app.logMode === 'runtime' }" @click="app.logMode = 'runtime'">运行日志</button>
      <button :class="{ active: app.logMode === 'http' }" @click="app.logMode = 'http'">HTTP Trace</button>
    </div>

    <article v-if="app.logMode === 'runtime'" class="card table-card">
      <div class="table-row table-head"><span>时间</span><span>级别</span><span>消息</span></div>
      <div v-if="app.filteredLogs.length === 0" class="empty-table">暂无运行日志</div>
      <div v-for="(entry, index) in app.filteredLogs" :key="`${entry.time}-${index}`" class="table-row">
        <span class="time-cell">{{ entry.time }}</span>
        <span><b class="level" :class="entry.level">{{ entry.level }}</b></span>
        <span>{{ entry.message }}</span>
      </div>
    </article>

    <article v-else class="card table-card">
      <div class="table-row trace-row table-head"><span>时间</span><span>请求</span><span>状态</span><span>大小</span><span>结果</span></div>
      <div v-if="app.httpTraces.length === 0" class="empty-table">暂无 HTTP Trace；默认只记录异常请求。</div>
      <button v-for="trace in app.httpTraces" :key="trace.id" class="table-row trace-row clickable" @click="app.openTrace(trace.id)">
        <span class="time-cell">{{ trace.startedAt }}</span>
        <span><b>{{ trace.method }}</b> {{ trace.path }}</span>
        <span>{{ trace.status }}</span>
        <span>{{ formatBytes(trace.requestBytes) }} → {{ formatBytes(trace.responseBytes) }}</span>
        <span>{{ trace.result }} · {{ trace.elapsedMs }} ms</span>
      </button>
    </article>
  </section>
</template>
