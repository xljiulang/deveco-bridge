<script setup lang="ts">
import {
  CheckCircle2,
  CircleUserRound,
  Copy,
  Cpu,
  KeyRound,
  LoaderCircle,
  Network,
  Play,
  RefreshCw,
  Square,
} from "@lucide/vue";
import { computed } from "vue";
import {
  formatContextWindow,
  formatTokens,
  quotaPeriodLabel,
  usagePercent,
} from "../format";
import {
  useAccountStore,
  useQuotaStore,
  useSessionStore,
  useUiStore,
} from "../stores/domainStores";

const session = useSessionStore();
const account = useAccountStore();
const quota = useQuotaStore();
const ui = useUiStore();
const quotaBucket = computed(() => quota.quotaState.data);
const percent = computed(() => usagePercent(quotaBucket.value));
const quotaStatus = computed(() => quota.quotaState.status);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <div>
        <p class="eyebrow">DEVECO BRIDGE</p>
        <div class="title-row">
          <h1>连接</h1>
          <span class="badge dot" :class="{ live: session.ready, busy: session.snapshot?.loginInProgress }">
            {{ session.statusLabel }}
          </span>
        </div>
      </div>
      <div v-if="session.accountConnected" class="head-actions">
        <button :class="session.gatewayListening ? 'danger' : 'primary'" :disabled="session.busy" @click="session.toggleGateway">
          <Square v-if="session.gatewayListening" :size="15" />
          <Play v-else :size="15" />
          {{ session.gatewayListening ? "停止网关" : "启动网关" }}
        </button>
      </div>
    </header>

    <div v-if="!session.accountConnected" class="signed-out">
      <div class="signed-out-icon" :class="{ busy: session.snapshot?.loginInProgress }">
        <LoaderCircle v-if="session.snapshot?.loginInProgress" class="spin" :size="30" />
        <CircleUserRound v-else :size="30" />
      </div>
      <p class="eyebrow">{{ session.snapshot?.loginInProgress ? "华为账号登录" : "需要华为账号" }}</p>
      <h2>{{ session.snapshot?.loginInProgress ? "正在等待浏览器授权" : "登录后开始本机代理" }}</h2>
      <p class="signed-out-copy">
        {{ session.snapshot?.loginInProgress
          ? "请在弹出的系统浏览器中完成华为账号登录，完成后窗口会自动更新；超过 2 分钟将自动结束等待。"
          : "DevEco Bridge 使用自己的华为登录态，不会读取或修改 DevEco Code 的凭据。" }}
      </p>
      <button v-if="!session.snapshot?.loginInProgress" class="primary large" :disabled="account.busy" @click="account.login">
        <CircleUserRound :size="17" />登录华为账号
      </button>
      <button
        v-else
        type="button"
        class="secondary large"
        :disabled="account.busy"
        @click="account.cancelLogin"
      >
        取消登录
      </button>
    </div>

    <div v-else class="stack">
      <div class="card-grid">
        <article class="card account-card">
          <div class="section-head">
            <div>
              <span class="card-label">华为账号</span>
              <h2>{{ session.snapshot?.account.displayName }}</h2>
            </div>
            <span class="badge" :class="session.gatewayListening ? 'live' : 'muted'">
              {{ session.gatewayListening ? "代理在线" : "代理停止" }}
            </span>
          </div>

          <div v-if="quotaBucket" class="quota">
            <div class="usage-summary">
              <span>{{ quotaPeriodLabel(quotaBucket.periodHours) }}</span>
              <strong>{{ formatTokens(quotaBucket.remaining) }} 剩余</strong>
            </div>
            <div class="progress-track" role="progressbar" :aria-valuenow="Math.round(percent)">
              <span
                :style="{
                  width: `${percent}%`,
                  minWidth: percent > 0 ? '2px' : '0',
                }"
              />
            </div>
            <div class="usage-meta">
              <span>已用 {{ formatTokens(quotaBucket.used) }}</span>
              <span>总额 {{ formatTokens(quotaBucket.total) }}</span>
            </div>
            <small v-if="quotaBucket.nextResetTime">
              下次重置：{{ quotaBucket.nextResetTime }} · {{ quotaBucket.periodHours }} 小时周期
            </small>
          </div>
          <div v-else class="quota quota-empty" :aria-busy="quotaStatus === 'loading'">
            <div class="usage-summary">
              <span>共享额度</span>
              <span class="quota-status">{{ quotaStatus === "loading" ? "读取中" : quotaStatus === "error" ? "读取失败" : "未读取" }}</span>
            </div>
            <p class="quota-empty-title">
              {{ quotaStatus === "loading" ? "正在读取额度…" : quotaStatus === "error" ? "额度读取失败" : "尚未读取额度信息" }}
            </p>
            <small>
              {{
                quotaStatus === "loading"
                  ? "请稍候，完成后会自动显示可用额度。"
                  : quotaStatus === "error"
                    ? (quota.quotaState?.error ?? "请稍后重新读取。")
                    : "登录后会自动读取，也可以手动重新读取。"
              }}
            </small>
            <button
              type="button"
              class="secondary compact quota-refresh"
              :disabled="quotaStatus === 'loading' || session.busy"
              @click="quota.refreshQuotaNow"
            >
              <LoaderCircle v-if="quotaStatus === 'loading'" class="spin" :size="14" />
              <RefreshCw v-else :size="14" />
              {{ quotaStatus === "loading" ? "读取中…" : "重新读取额度" }}
            </button>
          </div>

        </article>

        <article class="card">
          <div class="section-head">
            <div>
              <span class="card-label">本机网关</span>
              <h2><Network :size="16" /> OpenAI 兼容地址</h2>
            </div>
            <span class="badge" :class="session.gatewayListening ? 'live' : 'muted'">
              {{ session.gatewayListening ? "监听中" : "未监听" }}
            </span>
          </div>
          <div class="endpoint-url">
            <code :title="session.baseUrl">{{ session.baseUrl }}</code>
            <button class="secondary compact copy-button" @click="ui.copyValue('endpoint', session.baseUrl)">
              <CheckCircle2 v-if="ui.copiedKey === 'endpoint'" :size="14" />
              <Copy v-else :size="14" />
              {{ ui.copiedKey === "endpoint" ? "已复制" : "复制地址" }}
            </button>
          </div>
          <div class="hint-box">
            <KeyRound :size="15" />
            <span>客户端 API Key 可任意填写或留空</span>
          </div>
        </article>
      </div>

      <article class="card">
        <div class="section-head">
          <div>
            <span class="card-label">模型目录</span>
            <h2><Cpu :size="16" /> 可用于 Chat 与 Responses</h2>
          </div>
          <button class="secondary compact" :disabled="session.busy" @click="session.updateModels">
            <RefreshCw :size="14" />刷新目录
          </button>
        </div>
        <div v-if="session.models.length === 0" class="empty-state">
          <Cpu :size="28" aria-hidden="true" />
          <strong>暂无模型</strong>
          <span>点击“刷新目录”重试。</span>
        </div>
        <div v-else class="model-list">
          <section v-for="model in session.models" :key="model.id" class="model-item">
            <div class="model-item-head">
              <div>
                <strong>{{ model.displayName }}</strong>
                <code v-if="model.displayName !== model.id">{{ model.id }}</code>
              </div>
              <button class="secondary compact" @click="ui.copyValue(`model:${model.id}`, model.id)">
                <CheckCircle2 v-if="ui.copiedKey === `model:${model.id}`" :size="14" />
                <Copy v-else :size="14" />
                {{ ui.copiedKey === `model:${model.id}` ? "已复制" : "复制 ID" }}
              </button>
            </div>
            <div class="model-capabilities">
              <span>{{ formatContextWindow(model.contextWindow) }} 上下文</span>
              <span>{{ model.inputModalities.join(" / ") }}</span>
              <span v-if="model.supportsTools">工具调用</span>
              <span v-if="model.supportsStreaming">流式输出</span>
              <span v-if="model.supportsReasoning">推理</span>
            </div>
          </section>
        </div>
      </article>

    </div>
  </section>
</template>
