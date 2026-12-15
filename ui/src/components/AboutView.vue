<script setup lang="ts">
import { ExternalLink, FolderOpen, Info } from "@lucide/vue";
import type { DesktopApp } from "../composables/useDesktopApp";

defineProps<{ app: DesktopApp }>();
</script>

<template>
  <section class="page">
    <header class="page-head"><div><p class="eyebrow">ABOUT</p><h1>关于</h1></div></header>
    <div class="about-grid">
      <article class="card about-hero">
        <div class="brand-mark large">D</div>
        <div><span class="card-label">DEVECO BRIDGE</span><h2>本机 AI 代理</h2><p>版本 {{ app.snapshot?.version || "0.1.0" }}</p></div>
      </article>
      <article class="card">
        <h2><Info :size="16" />个人本机工具</h2>
        <p>DevEco Bridge 通过自己的华为账号登录，将 DevEco MaaS 转换为仅监听 127.0.0.1 的 OpenAI 兼容端点。</p>
        <p>它不是华为官方产品。内置接口可能随上游版本变化，请勿共享本机账号凭据。</p>
      </article>
      <article class="card">
        <h2><FolderOpen :size="16" />本机数据</h2>
        <p><b>运行日志</b><code>{{ app.snapshot?.logsPath }}</code></p>
        <p><b>HTTP Trace</b><code>{{ app.snapshot?.httpLogsPath }}</code></p>
        <button class="secondary" @click="app.showLogsFolder"><FolderOpen :size="15" />打开日志目录</button>
      </article>
      <article class="card">
        <h2><ExternalLink :size="16" />开源归属</h2>
        <p>界面与网关结构参考 MIT 许可的 CNB Bridge，并保留其归属声明。</p>
        <button class="secondary" @click="app.openUrl('https://github.com/xljiulang/cnb-bridge')">查看 CNB Bridge</button>
      </article>
    </div>
  </section>
</template>
