<script setup lang="ts">
import { ExternalLink, Info } from "@lucide/vue";
import type { DesktopApp } from "../composables/useDesktopApp";
import { injectAppContext } from "../stores/appContext";

const props = defineProps<{ app?: DesktopApp }>();
const app = injectAppContext(props.app);
</script>

<template>
  <section class="page">
    <header class="page-head">
      <div class="page-title">
        <p class="eyebrow">ABOUT</p>
        <h1>DevEco Bridge</h1>
        <p class="muted">把华为 DevEco MaaS 的内置模型安全连接到本机 loopback。</p>
      </div>
    </header>

    <article class="card details-card">
      <div class="section-head">
        <div>
          <span class="card-label">应用</span>
          <h2>
            <Info :size="16" aria-hidden="true" />
            应用信息
          </h2>
        </div>
      </div>
      <dl>
        <div>
          <dt>版本</dt>
          <dd><code>{{ app.snapshot?.version || "0.1.0" }}</code></dd>
        </div>
        <div><dt>运行方式</dt><dd>Tauri 桌面客户端</dd></div>
        <div><dt>本机端点</dt><dd><code>{{ app.baseUrl }}</code></dd></div>
        <div>
          <dt>项目主页</dt>
          <dd>
            <button
              type="button"
              class="inline-link project-home-action"
              @click="app.openProjectHome"
            >
              <ExternalLink :size="14" aria-hidden="true" />
              项目主页
            </button>
          </dd>
        </div>
        <div><dt>作者</dt><dd>老九</dd></div>
      </dl>
    </article>
  </section>
</template>
