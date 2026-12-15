<script setup lang="ts">
import {
  AlertTriangle,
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
import type { DesktopApp } from "../composables/useDesktopApp";
import {
  formatContextWindow,
  formatTokens,
  usagePercent,
} from "../format";

const props = defineProps<{ app: DesktopApp }>();
const percent = computed(() => usagePercent(props.app.quotaBucket));
</script>

<template>
  <section class="page">
    <header class="page-head">
      <div>
        <p class="eyebrow">DEVECO BRIDGE</p>
        <div class="title-row">
          <h1>连接</h1>
          <span class="badge dot" :class="{ live: app.ready, busy: app.snapshot?.loginInProgress }">
            {{ app.statusLabel }}
          </span>
        </div>
      </div>
      <div v-if="app.accountConnected" class="head-actions">
        <button :class="app.gatewayListening ? 'danger' : 'primary'" :disabled="app.busy" @click="app.toggleGateway">
          <Square v-if="app.gatewayListening" :size="15" />
          <Play v-else :size="15" />
          {{ app.gatewayListening ? "停止网关" : "启动网关" }}
        </button>
      </div>
    </header>

    <div v-if="!app.accountConnected" class="signed-out">
      <div class="signed-out-icon" :class="{ busy: app.snapshot?.loginInProgress }">
        <LoaderCircle v-if="app.snapshot?.loginInProgress" class="spin" :size="30" />
        <CircleUserRound v-else :size="30" />
      </div>
      <p class="eyebrow">{{ app.snapshot?.loginInProgress ? "华为账号登录" : "需要华为账号" }}</p>
      <h2>{{ app.snapshot?.loginInProgress ? "正在等待浏览器授权" : "登录后开始本机代理" }}</h2>
      <p class="signed-out-copy">
        {{ app.snapshot?.loginInProgress
          ? "请在弹出的系统浏览器中完成华为账号登录，完成后窗口会自动更新。"
          : "DevEco Bridge 使用自己的华为登录态，不会读取或修改 DevEco Code 的凭据。" }}
      </p>
      <button v-if="!app.snapshot?.loginInProgress" class="primary large" :disabled="app.busy" @click="app.login">
        <CircleUserRound :size="17" />登录华为账号
      </button>
    </div>

    <div v-else class="stack">
      <div class="card-grid">
        <article class="card account-card">
          <div class="section-head">
            <div>
              <span class="card-label">华为账号</span>
              <h2>{{ app.snapshot?.account.displayName }}</h2>
            </div>
            <span class="badge" :class="app.gatewayListening ? 'live' : 'muted'">
              {{ app.gatewayListening ? "代理在线" : "代理停止" }}
            </span>
          </div>

          <div v-if="app.quotaBucket" class="quota">
            <div class="usage-summary">
              <span>今日共享额度</span>
              <strong>{{ formatTokens(app.quotaBucket.remaining) }} 剩余</strong>
            </div>
            <div class="progress-track" role="progressbar" :aria-valuenow="Math.round(percent)">
              <span :style="{ width: `${percent}%` }" />
            </div>
            <div class="usage-meta">
              <span>已用 {{ formatTokens(app.quotaBucket.used) }}</span>
              <span>总额 {{ formatTokens(app.quotaBucket.total) }}</span>
            </div>
            <small v-if="app.quotaBucket.nextResetTime">
              下次重置：{{ app.quotaBucket.nextResetTime }} · {{ app.quotaBucket.periodHours }} 小时周期
            </small>
          </div>
          <p v-else class="empty-copy">尚未读取额度。</p>

          <div class="account-actions">
            <button class="secondary compact" :disabled="app.busy" @click="app.updateQuota">
              <RefreshCw :size="14" />刷新额度
            </button>
          </div>
        </article>

        <article class="card">
          <div class="section-head">
            <div>
              <span class="card-label">本机网关</span>
              <h2><Network :size="16" /> OpenAI 兼容地址</h2>
            </div>
            <span class="badge" :class="app.gatewayListening ? 'live' : 'muted'">
              {{ app.gatewayListening ? "监听中" : "未监听" }}
            </span>
          </div>
          <code class="endpoint-url">{{ app.baseUrl }}</code>
          <button class="secondary compact copy-button" @click="app.copyValue('endpoint', app.baseUrl)">
            <CheckCircle2 v-if="app.copiedKey === 'endpoint'" :size="14" />
            <Copy v-else :size="14" />
            {{ app.copiedKey === "endpoint" ? "已复制" : "复制地址" }}
          </button>
          <div class="hint-box">
            <KeyRound :size="15" />
            <span>客户端 API Key 可任意填写或留空。网关只监听 127.0.0.1。</span>
          </div>
        </article>
      </div>

      <article class="card">
        <div class="section-head">
          <div>
            <span class="card-label">模型目录</span>
            <h2><Cpu :size="16" /> 可用于 Chat 与 Responses</h2>
          </div>
          <button class="secondary compact" :disabled="app.busy" @click="app.updateModels">
            <RefreshCw :size="14" />刷新目录
          </button>
        </div>
        <div class="model-list">
          <section v-for="model in app.models" :key="model.id" class="model-item">
            <div class="model-item-head">
              <div>
                <strong>{{ model.displayName }}</strong>
                <code>{{ model.id }}</code>
              </div>
              <button class="secondary compact" @click="app.copyValue(`model:${model.id}`, model.id)">
                <CheckCircle2 v-if="app.copiedKey === `model:${model.id}`" :size="14" />
                <Copy v-else :size="14" />
                {{ app.copiedKey === `model:${model.id}` ? "已复制" : "复制 ID" }}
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

      <article class="card">
        <div class="section-head">
          <div><span class="card-label">连接流程</span><h2>本机运行状态</h2></div>
          <span class="card-meta">端口 {{ app.snapshot?.gateway.port }}</span>
        </div>
        <div class="pipeline">
          <div v-for="(step, index) in app.pipelineSteps" :key="step.label" class="step" :class="step.tone">
            <span class="step-icon">
              <CheckCircle2 v-if="step.tone === 'done'" :size="16" />
              <AlertTriangle v-else-if="step.tone === 'error'" :size="16" />
              <span v-else>{{ index + 1 }}</span>
            </span>
            <div><strong>{{ step.label }}</strong><small>{{ step.detail }}</small></div>
          </div>
        </div>
      </article>
    </div>
  </section>
</template>
