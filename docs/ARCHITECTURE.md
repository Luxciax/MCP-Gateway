# MCP Gateway v2 最终架构与实施定稿

> **版本**：v2.0-final（已整合本机实测摸底与 GPT 6.3 Astra 架构审核意见）  
> **仓库名称**：`MCP-Gateway`  
> **技术路线**：Rust 常驻后台服务（`gatewayd.exe`）+ 本机 CLI & AI 管理 MCP（`gwctl.exe`）+ Tauri 2 / Vue 3 / TypeScript 中文桌面面板（`desktop.exe`）

---

## 1. 产品定位与五条不可破坏的红线

为本机多个 MCP 服务（DreamWiki、Coding Tools、MCPX、WebCodex 等）提供统一的 Rust 常驻网关、持久 OAuth 2.1 授权与共享 Cloudflare 隧道接入，供网页版 ChatGPT / Gemini 稳定调用；同时提供**Windows 中文面板（参考 AuthMCP Gateway 1.6.2 风格）**和**AI 可直接配置的本机管理接口**。

五条核心约束：
1. **公网数据面与本机管理面严格物理隔离**：公网 HTTP 端口绝不提供任何配置修改、服务启停、密钥导出或命令执行接口。
2. **后台服务独占状态**：`gatewayd.exe` 是 SQLite 数据库与加密凭据的唯一管理者；桌面端与 CLI 不直接读写数据库。
3. **显式资源身份与受众隔离**：每个公网路由拥有唯一规范的 `resource_uri` 与明确的 `issuer_id`，绝不根据不可信的 `Host` / `X-Forwarded-*` 头动态拼接；禁止用一张令牌跨项目访问。
4. **每次 MCP 请求均校验授权**：Session ID 仅作为会话路由标识，绝不替代 Bearer Token 校验；默认拒绝未授权工具及高风险 MCP 扩展能力。
5. **故障域隔离**：单项目离线、报错或停用绝不干扰其他项目，也绝不自动重启共享 `Cloudflared` 隧道。

---

## 2. 本机摸底基线（只读核实）

- **共享隧道**：Windows 服务 `Cloudflared`（`Running` / `Automatic` / `LocalSystem`），远程 Token 托管 + `C:\Cloudflared\config\config.yml`（`protocol: http2`、`metrics: 127.0.0.1:20241`），`http://127.0.0.1:20241/ready` 可稳定读取 `readyConnections`。
- **现有 MCP 服务**：`CodingToolsMcp`（`127.0.0.1:8765/mcp`，同时支持静态 Bearer 与 OAuth；要求 POST 带 `Content-Length`、拒绝批量 JSON-RPC、协议基线 `2025-11-25` / `2025-06-18`），`MCPXRuntime`、`MCPXTunnel` 均运行中。
- **工具链**：`rustc 1.97.1`、`cargo 1.97.1`、`node v24.22.1`、`pnpm 11.15.1`、`cloudflared 2026.7.3` 均已就绪。

---

## 3. 核心架构决策（吸收审核修订）

### 3.1 OAuth 2.1 授权服务器与受保护资源
- **路由策略（子域名优先）**：首版主推**共享隧道 + 独立子域名**（如 `coding.example.com/mcp`、`wiki.example.com/mcp`，全部指向本机 `gatewayd` 同一监听端口），支持**统一授权服务器**（`auth.example.com`）与**同源授权服务器**（每个子域名共用同一套内部实现但对外呈现同源 issuer）两种可配置拓扑；单域名分路径（`/mcp/{slug}`）作为阶段 2 兼容扩展，避免首版被客户端按 Origin 缓存冲突阻塞。
- **不透明令牌 + 严格 RFC 9700 轮换（无重放宽限期）**：
  - Access Token 与 Refresh Token 均为高熵随机不透明令牌，数据库只保存 SHA-256 摘要，撤权立即生效。
  - 默认有效期（可配置）：授权码 3 分钟（单次消费）、Access Token 30 分钟、Refresh Token 空闲 30 天 / 绝对 90 天、强制 PKCE `S256`。
  - 每次刷新在 SQLite 事务内原子消费旧令牌并签发新令牌；若旧令牌被再次提交，判定为重放并撤销整个令牌家族。
- **DCR 持久化与信任分离**：
  - `POST /oauth/register` 校验回调 URI（精确匹配、禁通配符、禁任意远程 HTTP）并限速限额，**先事务落库再返回 `client_id`**，未授权客户端按过期策略清理；同时支持手工预注册。
  - 客户端生命周期清晰分离：`registered`（已登记）→ 关联有效 `oauth_grants`（已授权）→ `disabled`（已禁用）。
- **单机单所有者同意页**：
  - 所有者账号仅能通过本机 CLI/桌面端初始化（`gwctl owner init`），未初始化前公网授权接口保持关闭。
  - 口令使用 Argon2id 存储；登录态使用短期 `Secure; HttpOnly; SameSite=Lax` Cookie + 独立 CSRF + 一次性授权事务；同意页清晰展示客户端名称（标注是否手工预注册）、实际回调域名、目标项目、权限范围与离线访问提示。

### 3.2 MCP-Aware Streamable HTTP 代理
- **完整协议边界**：
  - `initialize` 按网关实际支持能力重写响应；`notifications/initialized`、`ping` 支持；`tools/list` 有界聚合分页并按授权过滤；`tools/call` 每次强制校验且**禁止自动重试**；
  - `resources/*`、`prompts/*`、`sampling/*`、`elicitation/*`、`roots/*` 及未知扩展方法**默认关闭**，按项目显式开放。
  - 项目工具策略分为 `deny_all`（默认）/ `allow_list` / `allow_all`（高风险确认），上游新增工具绝不自动进入白名单。
- **会话绑定与上游约束**：
  - 网关签发独立 `gateway_session_id`，严格绑定 `(project_id, route_id, client_id, grant_id, policy_version, upstream_session_id, protocol_version)`；撤权、停用或收紧策略时立即终止受影响会话；会话仅存有界内存（滑窗 TTL + 水位线 LRU 回收），不落库。
  - 转发上游时构造可信请求头（剥离入站 `Authorization`/`Cookie`/`X-Forwarded-*`），为 POST JSON-RPC 显式设置 `Content-Length`，永不透传公网 OAuth Token。
  - 上游 URL 默认仅允许明确登记的本机回环地址（`127.0.0.1` / `localhost` / `[::1]`），禁止重定向跟随与 `file://`；首版凭据适配仅支持 `none` 与 `static_bearer(secret_ref)`。
  - SSE 响应流支持可配置的 20 秒注释心跳（`: keepalive\n\n`）以防 Cloudflare 空闲断流，客户端断连时同步取消上游请求。

### 3.3 AI 可直接配置控制面（CLI + 本地 Admin MCP + Plan/Apply）
- **统一 Management API**：`desktop.exe`、`gwctl.exe`、`gwctl.exe mcp-admin`（本机 stdio MCP Server）三端共用 `gatewayd` 内部同一套 Management API，通过 Windows Named Pipe（`\\.\pipe\mcp-gateway-v2`，4 字节小端长度前缀 + UTF-8 JSON-RPC 2.0，单帧上限 1 MiB，`PIPE_REJECT_REMOTE_CLIENTS` + 显式 DACL + 调用者 SID 核验）通信。
- **三层风险分级与 Plan / Apply**：
  - **L0（只读观察）**：`status`、`project list/get`、`route list`、`grant list`、`health`、`logs`、`doctor` → AI/CLI/面板直接可用。
  - **L1（安全草稿与探测）**：`project create`（默认未发布）、`project plan`、`route plan`、`project probe`（仅做受控连接与协议探测，绝不调用业务工具）→ AI/CLI/面板直接可用。
  - **L2（高风险敏感操作）**：公开发布路由、启用 `allow_all`、绑定/轮换上游凭据、撤销授权、删除项目、恢复备份 → 必须通过 `plan` 生成带 `base_revision` 与过期时间的 `plan_id`，由可信确认路径批准后执行，**禁止通过 `--yes` 或 `approved=true` 绕过服务端校验**。
- **结构化契约**：CLI `--json` 模式 stdout 仅输出 JSON 信封（`api_version`、`ok`、`request_id`、`data`/`error`）；`mcp-admin` 模式 stdout 严格仅输出 MCP 协议消息，日志全部走脱敏 stderr。

### 3.4 Windows 服务、凭据保护与分层保活
- **服务身份与目录**：生产模式以低权限虚拟服务账号 `NT SERVICE\McpGateway` 原生运行（不依赖 WinSW，不用 `LocalSystem`），数据目录 `C:\ProgramData\MCP Gateway\{data,secrets,logs,backups}` 设最小 ACL；阶段 0 支持 `--console` 调试运行。
- **密钥与恢复**：使用随机主密钥（DEK）加密上游凭据，DEK 由 Windows 受保护存储封装，并支持导出「口令派生的加密恢复包」用于跨重装恢复；灾备回滚旧数据库快照时默认使旧令牌家族失效，防止已撤权令牌复活。
- **多维健康观测与防风暴保活**：
  - 分别记录 `process_alive`、`http_reachable`、`protocol_ready`、`auth_ready`、`public_reachable`；
  - `Cloudflared` 通过 `http://127.0.0.1:20241/ready` 只读观测，绝不自动重启；现有 `CodingToolsMcp` / `MCPXRuntime` 默认只读观测不抢管；
  - `gatewayd` 自身崩溃交由 Windows SCM 有限次阶梯恢复（5s → 30s → 120s，随后停止自动恢复并告警），首版不做激进 `abort()` 看门狗避免睡眠唤醒误杀。
- **旧入口迁移状态显式追踪**：每个项目记录迁移状态（`legacy` / `parallel` / `gateway_only` / `rollback`）与 `legacy_public_url`，在旧公网直连未下线前持续提示「仍有独立入口」。

---

## 4. 仓库结构与四阶段实施计划

```text
MCP-Gateway/
├── Cargo.toml
├── migrations/
│   └── 0001_init.sql           # 关系型 SQLite Schema（WAL + 外键）
├── crates/
│   ├── gateway-core/           # 领域模型、校验、状态机、脱敏错误码、SSRF 防护
│   ├── gateway-api/            # 统一 Management API DTO、IPC 帧协议、Plan/Apply 契约
│   ├── gateway-storage/        # SQLite WAL、迁移器、一致性备份、密钥封装
│   ├── gateway-oauth/          # OAuth 2.1、DCR、PKCE、RFC 8414/9728/8707/9700、同意页
│   └── gateway-proxy/          # Streamable HTTP 代理、会话绑定、工具策略、SSE 心跳
├── apps/
│   ├── gatewayd/               # 服务主程序（admin/ ipc/ health/ service/ + --console）
│   ├── gwctl/                  # 本机 CLI (--json) + mcp-admin (stdio MCP Server)
│   └── desktop/                # Tauri 2 + Vue 3 + TypeScript 中文桌面端与托盘
└── docs/
    └── ARCHITECTURE.md
```

| 阶段 | 核心目标 | 主要交付 |
| - | - | - |
| **阶段 0** | 核心协议与最小可行闭环 | Workspace + `core`/`api`/`storage`/`oauth`/`proxy` + `gatewayd --console` + 轻量 `gwctl`；子域名路由 + 完整 OAuth 2.1 + 协议代理 + 接入 Coding Tools 验证 ChatGPT/Gemini 双端连接、重启保留授权与刷新 |
| **阶段 1** | 正式 Windows 服务与 AI 管理 | 原生 Windows 服务（`NT SERVICE\McpGateway`）、Named Pipe ACL/SID 鉴权、完整 `gwctl` CLI + `gwctl mcp-admin`（L0/L1/L2 + Plan/Apply）、凭据加密与恢复包、多项目多子域名、Cloudflared 只读观测与分层健康检查 |
| **阶段 2** | 中文桌面面板与兼容扩展 | Tauri 2 + Vue 3 桌面端（参考 AuthMCP Gateway 1.6.2：总览/项目/隧道/授权/运维日志 + 托盘 + 暗色 + 可信确认交互）；按需补单域名路径模式与扩展凭据适配器 |
| **阶段 3** | 打包发布与平滑迁移 | WiX (MSI) 单安装包（含 WebView2 检测、升级停服备份、卸载保数据）、回归清单验收、逐步迁移 DreamWiki → Coding Tools → MCPX / WebCodex 并产出兼容性记录表 |
