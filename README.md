# Tradex

`tradex` 是一个 Rust workspace，目前包含面向外部调用的 `trade-web` 用户服务
和基于 `gpui-kit` 的桌面客户端 `trade-app`。

## 项目结构

```text
.
├── trade-domain/          # 纯领域：实体、领域枚举与应用错误
├── trade-contract/        # 对外契约：请求/响应 DTO、分页、OpenAPI 与 i18n
├── trade-core/            # 兼容门面：按旧路径重新导出领域与契约层
├── agent-team/            # 工具中立的 Agents Team 协议与 teamctl 控制平面
├── trade-web/             # Axum HTTP 服务、业务逻辑、PostgreSQL 适配器
│   ├── migrations/        # 嵌入式 SQLx 数据库迁移
│   ├── src/
│   └── tests/
├── trade-app/             # gpui-kit 桌面客户端（市场、账户与策略管理）
│   └── src/
│       ├── app.rs         # 应用组合根：窗口布局、导航与面板装配
│       ├── session.rs     # 账户会话：连接、登录、退出与网关注入
│       ├── gateway/       # 按领域拆分的网关 trait 与 HTTP 实现
│       └── ui/            # 账户、行情（图表/表格）、用户、仓位与委托面板
├── docs/                  # 架构优化计划等设计文档
├── .github/workflows/     # CI 质量门禁和真实数据库测试
├── compose.yaml           # 本地 PostgreSQL、MySQL 和 trade-web
└── Cargo.toml             # 纯 virtual workspace
```

根目录是 virtual workspace，默认成员为 `trade-web`，因此可以直接运行：

```bash
cargo run
```

### 架构约定

- `trade-web` 保持 `http -> service -> repository trait` 分层：handler 只处理协议与
  授权，业务编排和校验在 service，PostgreSQL 实现封装在 repository；领域实体位于
  `trade-domain`，HTTP DTO/OpenAPI/文案位于 `trade-contract`，两者不依赖 Axum、
  SQLx 等传输或存储实现。依赖方向为 `trade-contract -> trade-domain`，`trade-app`
  仅依赖领域与契约层；`trade-core` 保留为既有路径的兼容门面。
- 交易所能力由 `ExchangeService` 门面统一暴露，内部拆分为公开行情代理、私有账户
  与收益缓存、代理配置子服务；公开构造入口保持稳定。
- 仓储局部更新使用显式命令结构体（如 `MarketQuoteUpdate`、`StrategyUpdate`），
  多表写入继续在仓储层显式事务中完成。
- 共享字段校验集中在 `trade-web/src/services/validation.rs`；HTTP 集成测试与仓储
  契约测试分别位于 `trade-web/tests/` 下的 API 测试与 `repository_contract.rs`。
- `trade-app` 的服务端分页表格统一使用 `ui/table.rs` 的 `PaginationState` 管理
  页码、总数和翻页边界。
- 架构优化步骤与后续候选项见 [`docs/architecture-refactor-plan.md`](docs/architecture-refactor-plan.md)。
- Agents Team 研发流程、`teamctl` 控制平面与工具适配说明见
  [`agent-team/README.md`](agent-team/README.md) 与 [`AGENTS.md`](AGENTS.md)。
- Git 分支模型以 [`docs/branching.md`](docs/branching.md) 为准：`main` 为生产分支，
  `dev` 为默认集成分支；普通任务从 `dev` 创建并合入 `dev`，`release/x.y.z` 从 `dev`
  切出并经 PR 合入 `main`，`hotfix/x.y.z` 从 `main` 切出并经 PR 合入 `main`，
  发布/热修后将 `main` 回合并 `dev`。发布、热修、远端迁移与保护清单见
  [`docs/release-checklist.md`](docs/release-checklist.md)、
  [`docs/hotfix-checklist.md`](docs/hotfix-checklist.md) 与
  [`docs/branch-migration-checklist.md`](docs/branch-migration-checklist.md)。

## 本地启动

```bash
cp config.example.yml config.yml
# 编辑 config.yml，设置 database.url 和至少 32 字符的 auth.api_token
docker compose up -d postgres
cargo run
```

Linux / macOS 也可以使用仓库自带脚本：

```bash
./start.sh
./stop.sh          # 只停止 trade-web
./stop.sh --all    # 同时停止 PostgreSQL 容器
```

Windows PowerShell 使用等价的原生脚本（需要 Docker Desktop 和 Rust 工具链）：

```powershell
.\start.ps1
.\stop.ps1         # 只停止 trade-web
.\stop.ps1 -All    # 同时停止 PostgreSQL 容器
```

也可以直接运行 `start.cmd` / `stop.cmd`（Windows 默认执行策略下会以
`ExecutionPolicy Bypass` 调用对应 PowerShell 脚本）。

`config.yml` 包含服务、数据库、认证和日志的全部运行配置（示例见
`config.example.yml`），已被 `.gitignore` 忽略。也可通过 `CONFIG_FILE`
指定其他路径；同名环境变量（如 `DATABASE_URL`、`API_TOKEN`、`LOG_FORMAT`）
会覆盖 YAML 中的对应值，便于容器部署。

运行桌面客户端：

```bash
cargo run -p trade-app
```

在客户端中填入 `trade-web` 地址（默认 `http://localhost:3000`）后，可以直接
使用 `API_TOKEN` 点击“连接”，也可以使用邮箱密码点击“登录”获取会话令牌；
两种凭证都会在“市场 / 账户 / 策略管理”三个功能模块间共享同一连接：

- 右下角网络图标：点击展示币安、OKX、Bybit、Coinbase、Kraken 的可达状态与网络延迟，每 15 秒自动刷新。
- 左上角为用户头像入口，点击进入“账户管理”查看当前登录账户、连接方式与服务地址，并支持退出登录；未登录时会在账户管理页弹出登录对话框，登录入口不再全局常驻。登录或连接成功后会在本地用户配置目录暂存服务地址与会话令牌（Linux 默认 `~/.config/tradex/session.json`，macOS 默认 `~/Library/Application Support/tradex/session.json`，Windows 默认 `%APPDATA%\tradex\session.json`；可用 `TRADEX_CONFIG_DIR` 覆盖配置根目录，`TRADEX_SESSION_FILE` 单独覆盖会话文件；Unix 下权限为 `0600`）。应用重启时会自动调用 `/api/v1/auth/me` 校验令牌并恢复登录状态；若令牌失效则删除本地令牌并跳转到登录页面；主动退出登录也会撤销并清理本地令牌。
- “功能模块”侧边栏分为“市场 / 账户 / 策略管理”三大模块：
  - “市场”：应用启动后的默认模块，内部提供“现货 / 合约 / 美股代币”三个标签；“现货”默认展示币安交易所 `BTC/USDT` 实时
  行情及一张 K 线大图，顶部通过“分时 / 1 分钟 / 5 分钟 / 15 分钟 / 1 小时 / 4 小时 / 日线”标签切换（分时图基于 1 分钟 K 线绘制价格线、累计均价线与成交量）（每 5 秒
  自动刷新，由 `trade-web` 代理外部行情源，K 线固定柱宽，窗口变宽时展示更多历史 K 线（每周期默认拉取 500 根））；右侧展示 BTC/USDT 买卖各十档盘口（接口默认拉取 20 档、每秒刷新）；K 线下方展示成交量柱状图、MACD(12,26,9)（DIF/DEA/柱状图）与 RSI(14)（30/70 超卖超买参考线，悬停时同步显示对应指标值）；下方分页
  查看、新建、编辑和删除行情报价，新建表单的交易代码默认为 `BTC-USDT`；“现货”支持在 `BTC/USDT` 与 `BNB/USDT` 之间切换；“合约”复用同一 K 线/指标组件展示币安合约 `BTC/USDT` 行情；“美股代币”接入 OKX 公开行情，展示 `SOXL/USDT`（OKX `XSOXL-USDT`）的实时行情、K 线、MACD/RSI、成交量和十档盘口。
  - “账户”：内部提供“账户管理 / 仓位管理”两个标签。“账户管理”默认顶部参考 OKX 布局展示“总资产 / 今日收益 / 收益图表”，自动汇总全部交易所子账户的总权益与今日收益，并支持“最近一天 / 最近一周 / 最近一月 / 最近一年”收益波动曲线、精确区间收益/最高/最低数值以及悬停查看时间点收益；“账户管理”还包含当前平台账户信息、当前出口 IP（服务端访问交易所使用的代理/公网出口 IP）与“账户列表”，列表展示平台账户及已登录的币安 / OKX 子账户，支持通过弹窗填写子账户名称、API Key、API Secret（币安可选现货 / 合约账户类型，OKX 另需 Passphrase）后加入列表，点击列表中的子账户会通过服务端调用交易所私有接口查询并展示 Maker/Taker 手续费率、总权益、可用余额与未实现盈亏（币安现货按各币种余额折算 USDT，收益历史暂仅支持合约流水），也可从列表退出子账户；“代理配置”卡片可设置外部网络请求代理（默认填充 `http://127.0.0.1:7897`，开关默认关闭，关闭时所有外部请求一律直连、开启后统一走该代理，包括 WebSocket 行情流）；子账户列表保存在本地配置目录 `tradex/accounts.json`（`TRADEX_ACCOUNTS_FILE` 可覆盖，Unix 权限 `0600`）。“仓位管理”中“本地持仓”支持分页查看、按用户筛选、新建、编辑数量和成本价、删除持仓（若存在同代码行情，自动展示当前价、市值和浮动盈亏）；“币安仓位”支持输入币安 API Key 与 Secret 连接币安合约账户，展示当前非零仓位的交易对、方向、数量、开仓价、标记价、名义价值、未实现盈亏、杠杆与强平价，支持刷新和断开。凭证仅用于单次查询、不写入数据库。
- “策略管理”：与“市场 / 账户”同级，页面内提供“策略信息 / 策略模板”两个标签。策略信息分页查看、新建、编辑和删除策略（名称、类型、策略币对、参数），并支持对策略实例发起回测（币安现货 BTC/USDT，1h/1d，只做多，展示总收益、最大回撤、胜率、交易次数、权益曲线和交易明细），也可通过“回测历史”分页查看已持久化的历史运行记录并复盘某次回测的完整指标、权益曲线与交易明细；策略模板分页查看、新建、编辑和删除模板（模板名称、适用策略类型）；模板参数在编辑弹窗中以参数名/参数值逐行维护，新增或删除参数会同步到对应类型的策略实例。策略类型统一规范为大写英文（如 `GRID`、`MA_CROSS`）；默认包含“网格策略”模板（类型 `GRID`）。策略实例主信息（名称、类型、策略币对 `symbol` 等）存储于 `bus_strategies`，策略类型登记到资源表 `bus_resources` 以便后续权限控制；策略参数是动态配置，不放入资源表，实际参数以 `param_key` / `param_value` 一行一个参数的形式存入以 `strategy_id` 关联的竖向参数表 `bus_strategy_parameters`（不建数据库外键，由应用事务维护）；新建策略实例时在请求中填写 `symbol`（如 `BTC/USDT`）与参数即可针对该交易对生效。

服务默认监听 `http://localhost:3000`：

```text
GET /health          存活检查
GET /health/live     存活检查
GET /health/ready    数据库就绪检查
POST /api/v1/auth/register  用户注册（公开）
POST /api/v1/auth/login     邮箱密码登录并签发 24 小时会话令牌（公开）
POST /api/v1/auth/logout    撤销当前会话令牌（Bearer）
GET  /api/v1/auth/me        当前会话用户信息（会话 Token）
GET/POST /api/v1/users      用户列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/users/{id}
GET/POST /api/v1/market/quotes      行情报价列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/market/quotes/{id}
GET  /api/v1/market/exchange/ticker 币安实时行情，默认 BTC-USDT（公开）
GET  /api/v1/market/exchange/klines 币安 K 线（1m/5m/15m/1h/4h/1d，默认 BTC-USDT、1m，公开）
GET  /api/v1/market/exchange/depth 币安盘口（默认 BTC-USDT、20 档，公开）
GET  /api/v1/market/exchange/latency 各交易所公开接口延迟探测（公开）
POST /api/v1/market/exchange/binance/positions 币安合约账户当前仓位（Bearer；请求体提交 API Key/Secret，由服务端签名查询币安，凭证不落库）
POST /api/v1/market/exchange/subaccounts/overview 交易所子账户手续费率与收益概览（Bearer；支持 binance / okx，凭证不落库）
POST /api/v1/market/exchange/subaccounts/profit-history 交易所子账户收益波动历史（Bearer；按 account_id 落地每日收益打点；最近一周 / 一月 / 一年直接从每日打点实时聚合，无需重复请求交易所）
GET  /api/v1/market/exchange/proxy-setting 查询交易所请求代理配置（Bearer）
PUT  /api/v1/market/exchange/proxy-setting 更新交易所请求代理开关与地址并立即生效（Bearer）
GET/POST /api/v1/positions  持仓列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/positions/{id}
GET/POST /api/v1/orders     委托单列表与创建（Bearer）
GET/POST /api/v1/strategies 策略信息列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/strategies/{id}
GET/POST /api/v1/strategy-templates 策略模板列表与创建（Bearer）
POST /api/v1/backtests 策略回测（Bearer；BTC/USDT、币安现货、1h/1d、只做多）
GET  /api/v1/backtests 回测历史分页摘要（Bearer；支持 page、page_size、strategy_id，按 created_at/id 倒序）
GET  /api/v1/backtests/{id} 回测历史详情（Bearer；返回完整指标、权益曲线与交易明细）
GET/PATCH/DELETE /api/v1/strategy-templates/{id}
GET/PATCH/DELETE /api/v1/orders/{id}
GET /docs            Swagger UI
GET /openapi.json    生成的 OpenAPI 3.1 契约
```

## 质量门禁

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

真实 PostgreSQL 测试：

```bash
TEST_DATABASE_URL=postgres://tradex:tradex_local_password@127.0.0.1:5432/tradex \
  cargo test -p trade-web --test postgres_user_service -- --ignored
```

## 容器

```bash
API_TOKEN="$(openssl rand -hex 32)" docker compose up --build
```

生产环境应通过密钥管理系统注入 `API_TOKEN`/`API_TOKENS` 和数据库连接，不应把
真实密钥写入镜像或版本库。

Token 轮换时先通过 `API_TOKENS` 或 `auth.api_tokens` 同时配置新旧值，切换调用方后
再移除旧值。`logging.format` 设为 `json` 用于生产结构化日志；
`logging.filter`（或 `RUST_LOG`）可覆盖默认日志过滤级别。

日志同时输出到标准输出和文件，默认写入 `logs/trade-web_<日期>.log`（如
`logs/trade-web_2026-12-18.log`）。文件在跨天或达到 `logging.max_size_mb`
（默认 10 MiB）时触发滚动，同一天重启会追加到当日文件；最多保留
`logging.max_files`（默认 7）个日志文件。

共享 `API_TOKEN` 拥有管理权限；用户会话令牌只能读写本人持仓与委托单，可读取
行情，但不能管理用户与行情报价。用户管理列表、创建操作仅对服务 Token 开放。
交易所实时行情、K 线与盘口代理接口只读取公开市场数据，无需认证，供行情页在未登录
状态下默认展示。币安现货公开行情优先通过直连 WebSocket 流
（`market.binance_stream_url`，默认 `wss://data-stream.binance.vision/stream`）
订阅并写入内存缓存，连接不可用时自动回退 REST。外部网络请求代理默认关闭：关闭时
所有外部请求一律直连、不走任何代理；在桌面端“账户管理 → 代理配置”中打开开关后，
行情、账户、延迟探测、出口 IP 与 WebSocket 行情流等所有外部请求统一走配置的代理地址
（默认预填 `http://127.0.0.1:7897`，持久化在 `bus_exchange_proxy_settings`），对应接口为
`GET/PUT /api/v1/market/exchange/proxy-setting`。桌面端到 `trade-web` 的本机连接不受该开关影响。
币安账户仓位接口需要本地 API Token 鉴权，且调用方需提供具有合约账户读取权限的币安 API Key/Secret。币安合约接口基址可通过 `market.binance_futures_base_url` 或 `MARKET_BINANCE_FUTURES_BASE_URL` 配置，默认 `https://fapi.binance.com`；OKX 接口基址通过 `market.okx_base_url` 或 `MARKET_OKX_BASE_URL` 配置，默认 `https://www.okx.com`。

## 国际化

错误响应文案支持简体中文（`zh-CN`）和英语（`en-US`）。服务根据请求头
`Accept-Language` 按权重协商语言，并在响应中返回 `Content-Language` 和
`Vary: Accept-Language`。机器可读的错误 `code` 不随语言变化。

例如：

```bash
curl -H "Accept-Language: en-US" http://localhost:3000/api/v1/users
```

未提供可匹配语言时使用 `server.default_locale`（或 `DEFAULT_LOCALE`），默认值为
`zh-CN`。

## 数据库命名规范

业务表统一使用 `bus_` 前缀，例如 `bus_users`；系统及基础设施表统一使用
`sys_` 前缀，例如 `sys_outbox`。约束和索引名称基于完整表名生成。SQLx 自有
迁移记录表 `_sqlx_migrations` 是明确例外，不做重命名。详细规则见
`trade-web/migrations/README.md`。

用户资料保存在 `bus_users`，密码登录凭据保存在 `bus_user_credentials`，通过
`user_id` 一对一关联。每张应用表都使用独立的 `id` 主键，不使用数据库外键，
关联完整性由应用事务维护。

### 单实例限制

`trade-app` 启动时会在本地回环地址独占绑定固定端口作为单实例锁。已有实例运行时再次启动会被拒绝并退出；进程退出或异常终止后端口由操作系统自动释放。
