<script setup lang="ts">
import {
  AlertTriangle,
  FileText,
  FolderOpen,
  ListFilter,
  RefreshCw,
  ScrollText,
} from "@lucide/vue";
import SelectMenu from "./SelectMenu.vue";
import { computed } from "vue";
import { formatBytes, formatLocalTimestamp } from "../format";
import { useLogsStore } from "../stores/domainStores";

const logs = useLogsStore();
const runtimeStatus = computed(
  () => logs.runtimeLogsState.status,
);
const httpStatus = computed(
  () => logs.httpTracesState.status,
);
const activeLogsPath = computed(() =>
  logs.logMode === "runtime"
    ? (logs.snapshot?.logsPath ?? "")
    : (logs.snapshot?.httpLogsPath ?? ""),
);
</script>

<template>
  <section class="page">
    <header class="page-head logs-page-head">
      <div class="page-title">
        <p class="eyebrow">LOGS</p>
        <h1>日志</h1>
      </div>
      <div class="head-actions log-toolbar">
        <div class="mode-switch" role="group" aria-label="日志类型">
          <button
            type="button"
            :class="{ active: logs.logMode === 'runtime' }"
            :aria-pressed="logs.logMode === 'runtime'"
            @click="logs.logMode = 'runtime'; logs.loadLogs()"
          >
            运行日志
          </button>
          <button
            type="button"
            :class="{ active: logs.logMode === 'http' }"
            :aria-pressed="logs.logMode === 'http'"
            @click="logs.logMode = 'http'; logs.loadHttpTraces()"
          >
            HTTP 记录
          </button>
        </div>
        <div
          v-if="logs.logMode === 'runtime'"
          class="filter-control"
          title="筛选日志级别"
        >
          <ListFilter :size="15" aria-hidden="true" />
          <SelectMenu
            v-model="logs.logFilter"
            :options="logs.logLevelOptions"
            aria-label="日志级别"
          />
        </div>
        <button
          type="button"
          class="secondary"
          @click="logs.logMode === 'runtime' ? logs.loadLogs() : logs.loadHttpTraces()"
        >
          <RefreshCw
            :size="15"
            aria-hidden="true"
            :class="{
              spin:
                logs.logMode === 'runtime'
                  ? runtimeStatus === 'loading'
                  : httpStatus === 'loading',
            }"
          />
          刷新
        </button>
      </div>
    </header>
    <div class="log-path-row">
      <p class="muted code-path" :title="activeLogsPath || undefined">
        {{ activeLogsPath }}
      </p>
      <button
        type="button"
        class="ghost log-folder-action"
        @click="logs.showLogsFolder"
      >
        <FolderOpen :size="15" aria-hidden="true" />
        打开目录
      </button>
    </div>

    <div v-if="logs.logMode === 'runtime'" class="log-list">
      <div
        v-if="logs.logs.length === 0"
        class="empty-state"
      >
        <ScrollText :size="28" aria-hidden="true" />
        <strong>{{ runtimeStatus === "loading" ? "正在加载日志…" : runtimeStatus === "error" ? "日志加载失败" : "暂无日志" }}</strong>
        <span>{{ runtimeStatus === "error" ? (logs.runtimeLogsState.error ?? "请点击刷新重试。") : runtimeStatus === "loading" ? "正在读取运行日志。" : "应用运行信息会显示在这里。" }}</span>
      </div>
      <div
        v-else-if="logs.filteredLogs.length === 0"
        class="empty-state"
      >
        <ListFilter :size="28" aria-hidden="true" />
        <strong>暂无匹配日志</strong>
        <span>请调整日志级别筛选条件。</span>
      </div>
      <template v-else>
        <div
          v-for="(entry, index) in logs.filteredLogs"
          :key="`${entry.time}-${index}`"
          class="log-row"
        >
          <span class="log-time" :title="entry.time">{{ formatLocalTimestamp(entry.time) }}</span>
          <span class="log-level" :class="entry.level">{{ entry.level }}</span>
          <span class="log-message">{{ entry.message }}</span>
        </div>
      </template>
    </div>

    <template v-else>
      <div class="trace-warning">
        <AlertTriangle :size="16" aria-hidden="true" />
        上游报文包含认证头、Cookie、API Key 和完整对话正文，请勿直接分享。
        当前设置为记录{{
          logs.snapshot?.settings.httpLogFilter === "all"
            ? "所有请求"
            : "仅异常请求"
        }}。
      </div>
      <div class="http-log-list">
        <div
          v-if="logs.httpTraces.length === 0"
          class="empty-state"
        >
          <ScrollText :size="28" aria-hidden="true" />
          <strong>{{ httpStatus === "loading" ? "正在加载 HTTP 记录…" : httpStatus === "error" ? "HTTP 记录加载失败" : "暂无 HTTP 记录" }}</strong>
          <span>{{ httpStatus === "error" ? (logs.httpTracesState.error ?? "请点击刷新重试。") : httpStatus === "loading" ? "正在读取 HTTP Trace。" : "请求发往上游并收到响应后，会写入一对报文文件。" }}</span>
        </div>
        <template v-else>
          <div class="http-log-header" aria-hidden="true">
            <span>请求</span>
            <span>协议</span>
            <span>状态</span>
            <span>请求 / 响应大小</span>
            <span>耗时</span>
          </div>
          <button
            v-for="trace in logs.httpTraces"
            :key="trace.id"
            type="button"
            class="http-log-row"
            :aria-label="`${trace.method} ${trace.path}，状态 ${trace.status}，请求 ${formatBytes(trace.requestBytes)}，响应 ${formatBytes(trace.responseBytes)}，耗时 ${trace.elapsedMs} 毫秒，点击在文件夹中定位 meta.json`"
            @click="logs.openTrace(trace.id)"
          >
            <span class="http-log-main">
              <strong>{{ trace.method }} {{ trace.path }}</strong>
              <small :title="trace.startedAt">{{ formatLocalTimestamp(trace.startedAt) }}</small>
            </span>
            <span class="http-log-protocol">{{ trace.protocol }}</span>
            <span
              class="badge mono http-log-status"
              :class="trace.status >= 400 ? 'danger' : 'live'"
            >
              {{ trace.status }}
            </span>
            <span class="http-log-size">
              {{ formatBytes(trace.requestBytes) }} /
              {{ formatBytes(trace.responseBytes) }}
            </span>
            <span class="http-log-duration">{{ trace.elapsedMs }} ms</span>
            <span
              v-if="trace.requestTruncated || trace.responseTruncated"
              class="badge warn http-log-truncated"
            >
              已截断
            </span>
            <FileText :size="15" aria-hidden="true" />
          </button>
        </template>
      </div>
    </template>
  </section>
</template>
