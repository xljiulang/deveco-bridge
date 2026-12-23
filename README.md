# DevEco Bridge

DevEco Bridge 是一个个人本机桌面工具：通过独立的华为账号登录连接 DevEco MaaS，并只在 `127.0.0.1` 暴露 OpenAI 兼容接口。

它不是华为官方产品。DevEco MaaS 的内部接口可能随上游变化；请自行确认账号与服务条款，不要共享登录凭据或把本工具改造成公网中继。

## 功能

- Tauri 2 + Vue 3 桌面界面：连接、设置、日志、关于、账号菜单、额度和托盘。
- 独立浏览器登录与 Token 刷新，不读取或修改 DevEco Code 的登录数据。
- Windows DPAPI 加密保存多个华为账号，同一时间只有一个活动账号。
- 本机 OpenAI 兼容接口：
  - `GET /v1/models`
  - `GET /v1/models/{id}`
  - `POST /v1/chat/completions`
  - `POST /v1/responses`
  - `OPTIONS`
- 默认地址：`http://127.0.0.1:11234/v1`。
- 客户端 API Key 可任意填写或留空；网关拒绝非回环浏览器 Origin。
- 上游统一使用流式 Chat Completions；非流式请求在本地聚合。
- 支持工具调用分片和 Responses ↔ Chat 转换。
- HTTP Trace 支持“仅异常/全部”，Authorization、Cookie 和 API Key 永远脱敏。

## 限制

- Responses API 为本地协议转换，不支持服务端 `previous_response_id` 状态。
- 上游无法表达的 hosted tools 会被忽略或拒绝。
- `developer` 角色会在发送前转换为 `system`。
- 所有模型使用上游原始模型 ID，例如 `DeepSeek-V4.1-Flash-1017`、`GLM-5.3`。
- 当前只提供 Windows 桌面构建。

## 数据位置

```text
%APPDATA%\deveco-bridge\
  accounts.bin      DPAPI 加密账号
  settings.json
  models-cache.json
  logs\
```

## 开发与测试

```powershell
npm --prefix ui install
cargo test --workspace
npm --prefix ui test
npm --prefix ui run typecheck
npm --prefix ui run test:e2e
npm --prefix ui run build
cargo check --workspace
```

构建 debug 桌面程序：

```powershell
pwsh -File scripts/build-debug.ps1
```

输出：

```text
target\debug\deveco-bridge.exe
```

## 开源归属

界面布局、网关结构和部分实现思路参考 MIT 许可的 [CNB Bridge](https://github.com/xljiulang/cnb-bridge)。原项目版权与许可保留在 `LICENSE` 中。
