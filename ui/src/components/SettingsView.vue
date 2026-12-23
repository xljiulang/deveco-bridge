<script setup lang="ts">
import { CheckCircle2, Power, Save, ScrollText, Server } from "@lucide/vue";
import { computed } from "vue";
import SelectMenu from "./SelectMenu.vue";
import { validatePort } from "../format";
import type { DesktopApp } from "../composables/useDesktopApp";
import { injectAppContext } from "../stores/appContext";

const props = defineProps<{ app?: DesktopApp }>();
const app = injectAppContext(props.app);
const portError = computed(() =>
  validatePort(Number(app.settingsDraft.localPort)),
);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <div><p class="eyebrow">SETTINGS</p><h1>设置</h1></div>
      <div class="head-actions">
        <span v-if="app.settingsDirty" class="badge warn">未保存</span>
        <button
          :class="app.settingsDirty ? 'primary' : 'secondary'"
          :disabled="app.busy || !app.settingsDirty || Boolean(portError)"
          @click="app.save"
        >
          <Save v-if="app.settingsDirty" :size="15" /><CheckCircle2 v-else :size="15" />
          {{ app.busy ? "保存中…" : app.settingsDirty ? "保存" : "已保存" }}
        </button>
      </div>
    </header>

    <div class="settings-stack">
      <article class="card settings-card">
        <div class="settings-copy">
          <span class="card-label">连接</span>
          <h2><Server :size="16" />本机网关端口</h2>
          <p>OpenAI 兼容端点只监听 127.0.0.1，修改后网关会立即重新绑定。</p>
        </div>
        <label class="settings-field">
          <span>监听端口</span>
          <input
            v-model.number="app.settingsDraft.localPort"
            type="number"
            min="1"
            max="65535"
            :aria-invalid="Boolean(portError)"
            :aria-describedby="portError ? 'gateway-port-error' : 'gateway-port-hint'"
          />
          <small v-if="portError" id="gateway-port-error" class="field-error" role="alert">
            {{ portError }}
          </small>
          <small v-else id="gateway-port-hint">
            默认使用 11234；如果端口被占用，请改用其它端口。
          </small>
        </label>
      </article>

      <article class="card settings-card">
        <div class="settings-copy">
          <span class="card-label">日志</span>
          <h2><ScrollText :size="16" />HTTP Trace</h2>
          <p>控制请求日志写入范围。Authorization、Cookie 和 API Key 始终脱敏。</p>
        </div>
        <div class="settings-field narrow">
          <span>记录策略</span>
          <SelectMenu
            v-model="app.settingsDraft.httpLogFilter"
            :options="app.httpLogOptions"
            aria-label="HTTP 日志记录策略"
          />
          <small>错误、断流和客户端中断在两种策略下都会保留。</small>
        </div>
      </article>

      <article class="card settings-card">
        <div class="settings-copy">
          <span class="card-label">桌面</span>
          <h2><Power :size="16" />启动行为</h2>
          <p>控制应用是否随 Windows 登录自动启动。</p>
        </div>
        <label class="switch-row">
          <input v-model="app.settingsDraft.launchAtLogin" type="checkbox" />
          <span><strong>登录 Windows 时自动启动</strong><small>自动启动后在托盘保持隐藏。</small></span>
        </label>
      </article>
    </div>
  </section>
</template>
