# MCP Gateway v2

Windows 常驻多项目 MCP 网关，提供统一的 OAuth 2.1 持久授权、共享 Cloudflare 隧道接入、中文桌面面板与 AI 可直接配置的本机管理接口。

## 三大组件

- **`gatewayd.exe`**（`apps/gatewayd`）：Rust 后台网关，支持 `--console` 控制台调试与 `--service` 原生 Windows 服务（服务名 `McpGateway`）。负责多项目子域名路由、OAuth 2.1 + DCR 持久化 + Refresh 严格轮换、MCP Streamable HTTP 安全代理、`Cloudflared`（`127.0.0.1:20241/ready`）只读观测、DPAPI 主密钥封装与 SQLite WAL 存储。
- **`gwctl.exe`**（`apps/gwctl`）：本机命令行工具（统一 `--json` 信封输出）与内置本机管理型 MCP Server（`gwctl mcp-admin`，stdio JSON-RPC 2.0），供终端用户与 AI 助手直接查看状态、建草稿、探测上游工具、提变更计划与查脱敏日志（高危 L2 操作强制需所有者口令确认，AI 无法自批）。
- **`mcp-gateway-desktop`**（`apps/desktop`）：Tauri 2 + Vue 3 + TypeScript + Tailwind CSS + Lucide 中文桌面管理面板与系统托盘。关闭窗口自动缩到托盘，退出桌面端不会停止后台 `gatewayd`。

## 快速开始（本机试用）

### 1. 启动后台网关（控制台模式）

```powershell
cd MCP-Gateway
cargo run --bin gatewayd -- --console --listen 127.0.0.1:18787 --data-dir data
```

> 默认只读监测本机 `Cloudflared` 服务及 `http://127.0.0.1:20241/ready`，不会修改或重启现有隧道与任何已有服务。

### 2. 启动中文桌面面板

```powershell
cd MCP-Gateway\apps\desktop
pnpm tauri dev
```

首次打开后：
1. 在「状态总览」点击**初始化所有者口令**（或运行 `cargo run --bin gwctl -- owner init`）；
2. 在「隧道与路由」添加授权域名（如 `https://auth.example.com`）；
3. 在「MCP 项目」新增本地 MCP（如 Coding Tools `http://127.0.0.1:8765/mcp`）→ 点「检查连接与工具」→ 勾选白名单工具 → 点「发布到公网」并输入所有者口令确认；
4. 在 Cloudflare Zero Trust 控制台将对应子域名指向 `http://127.0.0.1:18787`，即可把公网地址粘贴到网页版 ChatGPT / Gemini。

### 3. 接入 AI 助手直接配置（`gwctl mcp-admin`）

先编译发行版或调试版 `gwctl.exe`：

```powershell
cargo build --release --bin gatewayd --bin gwctl
```

在 Kettu / Claude / Codex 的 MCP 配置中添加：

```json
{
  "mcpServers": {
    "mcp-gateway-admin": {
      "command": "C:\\Program Files\\MCP Gateway\\gwctl.exe",
      "args": ["mcp-admin"]
    }
  }
}
```

### 4. 查看 Windows 服务安装命令预览（只读，不自动修改系统）

```powershell
cargo run --bin gwctl -- service hint --json
```

详细架构、安全边界与分期规划见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)。
