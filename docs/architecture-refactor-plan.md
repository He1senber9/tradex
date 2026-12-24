# Tradex 架构优化执行计划

本计划承接前期架构评审与已完成的安全/健壮性修复，记录本轮可安全落地的分层、
契约与桌面端状态整理步骤。每一步都要求通过现有质量门禁后单独提交并推送。

## 已完成基线

以下工作在进入本计划前已经完成并推送（提交 `2415605` 及之前）：

- 配置与状态脱敏：`Config`、`AppSettings` 的 `Debug` 输出对数据库连接串、API
  Token、代理地址等敏感字段做 `[REDACTED]` / 计数替换。
- 收益同步锁分片：同步锁从无界 `HashMap` 改为固定 64 个 `tokio::sync::Mutex`
  分片，按 `owner_key + account_id + exchange` 哈希定位。
- 收益缓存按调用主体隔离：新增迁移 `0017_scope_profit_history_cache_by_owner.sql`，
  仓储接口、服务与 HTTP handler 贯穿 `ProfitHistoryOwner`。
- 交易所基址配置化：`MARKET_OKX_BASE_URL` 纳入 `Config` 与 `MarketSection`，
  请求构造不再直接读取进程环境变量。
- 共享校验模块：`trade-web/src/services/validation.rs` 统一分页、交易代码、价格、
  涨跌幅、数量校验，消除服务之间的反向依赖。
- 授权与集成测试：补齐全部受保护路由的未认证/非法 Token 测试、会话用户越权测试。
- 测试基础设施：抽取 `trade-web/tests/common/mod.rs` 共享内存仓储 testkit，新增
  `trade-web/tests/repository_contract.rs` 仓储契约测试（PostgreSQL 用例默认忽略，
  通过 `TEST_DATABASE_URL` 显式运行）。

## 约束与质量门禁

- Workspace 为 `trade-core`、`trade-web`、`trade-app`，edition 2024，禁用 `unsafe`。
- 分层保持 `http -> service -> repository trait`；`trade-core` 不依赖 Axum、SQLx 等
  传输/存储实现。
- 保持现有公开构造入口，例如 `ExchangeService::new`、`with_latency`、`with_sources`。
- 每个步骤完成后运行：

```bash
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test -p trade-web
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

> Windows 本地如遇到 `ring` 的调试信息编译错误，可在命令前设置
> `$env:CARGO_PROFILE_DEV_DEBUG='0'` 规避；该设置不影响代码本身。

## 执行步骤

### 步骤 1：拆分 `ExchangeService` 内部编排职责

- 将 `trade-web/src/services/exchange/mod.rs` 中的行情代理、账户查询、代理配置和
  收益历史同步拆分为更小的内部子服务模块，`ExchangeService` 保留稳定公共门面与现有
  构造入口。
- `ExchangeMarketSource`、`ExchangeAccountSource`、`ExchangeLatencyProbe` 等 trait
  与 `ProfitHistoryOwner` 的公开路径保持不变。
- 收益历史分片锁、`ProfitHistoryStore` 调用与缓存降级逻辑保持现有行为。
- 验收：现有 `trade-web` 集成测试、单元测试全部通过，新增/保留必要单元测试覆盖
  子服务委托行为。

### 步骤 2：显式化仓储局部更新命令

- 为行情报价、持仓、委托单、策略、策略模板、用户的局部更新引入显式命令结构体
  （命令结构放在语义所属模块，字段仍使用领域类型），替换仓储 trait 中多个并列
  `Option` 参数，降低参数顺序误用风险。
- 同步更新 PostgreSQL 实现、服务层调用、共享内存替身、契约测试与 PostgreSQL
  契约测试。
- 确认多表写入（用户注册与凭据、策略/模板与参数、收益缓存）继续在仓储层使用显式
  事务边界，不引入跨仓储隐式事务。
- 验收：`trade-web` 单元测试、API 集成测试、仓储契约测试全部通过。

### 步骤 3：统一桌面端分页状态与表格子视图

- 在 `trade-app/src/ui/table.rs` 抽取可复用的分页状态类型，封装页码、总数、上一页/
  下一页判定和页码更新。
- 迁移行情、策略、策略模板、本地持仓面板到统一分页状态，减少重复的
  `page` / `total` 字段与分页按钮边界判断。
- 为分页状态补充单元测试，覆盖首页、中间页、末页、空列表等边界。
- 验收：`cargo check`、`clippy`、`doc` 通过；`trade-app` 原有非文件权限相关测试通过。

### 步骤 4：同步架构文档与最终门禁复核

- 更新 `README.md` 的项目结构与分层说明，指向本计划文档，并记录仓储命令结构、
  桌面端分页状态等约定。
- 重新执行全部质量门禁，检查工作区 diff 无无关改动。
- 验收：文档通过 `cargo doc` 检查，工作区干净并可推送。

## 执行记录

| 步骤 | 状态 | 提交 |
| --- | --- | --- |
| 步骤 1：拆分 `ExchangeService` 内部编排职责 | 已完成 | `95b491a` |
| 步骤 2：显式化仓储局部更新命令 | 已完成 | `9dd6619` |
| 步骤 3：统一桌面端分页状态与表格子视图 | 已完成 | `2819826` |
| 步骤 4：同步架构文档与最终门禁复核 | 已完成 | 当前文档提交 |
| 步骤 5：拆分 `trade-domain` 与 `trade-contract` | 已完成 | `deea804` |
| 步骤 6：切换消费方直接依赖分层 crate | 已完成 | 当前提交 |

## 第二阶段：`trade-core` 领域与契约分层

> 历史说明：本计划编写时仓库默认主干为 `main`。当前分支模型已迁移为
> `master`（生产）/ `dev`（默认集成），详见 `docs/branching.md`；以下 `main`
> 仅描述迁移前基线，不用于新任务或 PR 目标。

第二阶段从 `refactor/architecture-phase2` 独立分支和 git worktree 开展，不直接向长期
分支（迁移前为 `main`，现为 `dev`/`master`）提交；每个步骤完成后推送功能分支，合入
`dev` 前通过评审或 PR 流程，发布/热修按 `docs/branching.md` 与对应检查单执行。

### 步骤 5：拆分 `trade-domain` 与 `trade-contract`

- 新增 `trade-domain` crate，承载数据库实体、领域枚举、内部收益事件等纯领域模型
  以及 `error` 应用错误。
- 新增 `trade-contract` crate，承载 HTTP 请求/响应 DTO、分页模型、OpenAPI 契约与
  `i18n` 错误文案；仅依赖 `trade-domain`，不依赖 Axum/SQLx。
- `trade-core` 保留为兼容门面，将两个 crate 按原 `models::*`、`error`、`i18n` 路径
  重新导出，避免一次性破坏调用方。
- 验收：workspace 编译、clippy、测试与文档门禁全部通过，现有 API/桌面端行为不变。

### 步骤 6：切换消费方直接依赖分层 crate

- 为 `trade-web`、`trade-app` 增加对 `trade-domain`、`trade-contract` 的直接依赖，
  将仓储、服务、桌面端对实体与 DTO 的引用逐步改为直接来自对应 crate。
- 保留 `trade-core` 兼容门面用于旧路径，验证新分层不产生循环依赖。
- 验收：`cargo tree` / `cargo check --workspace` 确认依赖方向为
  `trade-contract -> trade-domain`、`trade-web/trade-app -> trade-domain + trade-contract`。

## 后续候选（本轮暂不执行）

- 领域类型 ID 全面 newtype 化：需要同步调整 serde/OpenAPI/桌面端字段类型，改动面
  大于本轮范围，后续以兼容反序列化为前提逐步推进。
- 真实 PostgreSQL 迁移与契约测试：`0017` 迁移和 `repository_contract` 的 PostgreSQL
  用例需要在具备一次性测试库的环境中设置 `TEST_DATABASE_URL` 后运行确认。
