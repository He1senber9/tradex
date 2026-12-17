# Tradex

`tradex` 是一个 Rust workspace，目前包含面向外部调用的 `trade-web` 用户服务
和基于 `gpui-kit` 的桌面客户端 `trade-app`。

## 项目结构

```text
.
├── trade-core/           # 共享领域：模型、应用错误、国际化
│   └── src/
├── trade-web/             # Axum HTTP 服务、业务逻辑、PostgreSQL 适配器
│   ├── migrations/        # 嵌入式 SQLx 数据库迁移
│   ├── src/
│   └── tests/
├── trade-app/             # gpui-kit 桌面客户端（用户、行情、仓位与委托管理）
│   └── src/
│       ├── gateway/       # 访问 trade-web 的 HTTP 网关抽象
│       └── ui/            # 用户管理面板等视图
├── .github/workflows/     # CI 质量门禁和真实数据库测试
├── compose.yaml           # 本地 PostgreSQL、MySQL 和 trade-web
└── Cargo.toml             # 纯 virtual workspace
```

根目录是 virtual workspace，默认成员为 `trade-web`，因此可以直接运行：

```bash
cargo run
```

## 本地启动

```bash
cp trade-web/.env.example .env
# 编辑 .env，设置 DATABASE_URL 和至少 32 字符的 API_TOKEN
docker compose up -d postgres
cargo run
```

运行桌面客户端：

```bash
cargo run -p trade-app
```

在客户端中填入 `trade-web` 地址（默认 `http://localhost:3000`）后，可以直接
使用 `API_TOKEN` 点击“连接”，也可以使用邮箱密码点击“登录”获取会话令牌；
两种凭证都会在四个页面间共享同一连接：

- “用户管理”：分页查看、新建、编辑和删除用户。
- “行情展示”：分页查看、新建、编辑和删除行情报价。
- “仓位管理”：分页查看、按用户筛选、新建、编辑数量和成本价、删除持仓；
  若存在同代码行情，自动展示当前价、市值和浮动盈亏。
- “委托管理”：分页查看委托单、新建委托、标记成交、撤单和删除。

服务默认监听 `http://localhost:3000`：

```text
GET /health          存活检查
GET /health/live     存活检查
GET /health/ready    数据库就绪检查
POST /api/v1/auth/register  用户注册（公开）
POST /api/v1/auth/login     邮箱密码登录并签发 24 小时会话令牌（公开）
POST /api/v1/auth/logout    撤销当前会话令牌（Bearer）
GET/POST /api/v1/users      用户列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/users/{id}
GET/POST /api/v1/market/quotes      行情报价列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/market/quotes/{id}
GET/POST /api/v1/positions  持仓列表与创建（Bearer）
GET/PATCH/DELETE /api/v1/positions/{id}
GET/POST /api/v1/orders     委托单列表与创建（Bearer）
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

Token 轮换时先通过 `API_TOKENS` 同时配置新旧值，切换调用方后再移除旧值。
`LOG_FORMAT=json` 用于生产结构化日志；`RUST_LOG` 可覆盖默认日志过滤级别。

## 国际化

错误响应文案支持简体中文（`zh-CN`）和英语（`en-US`）。服务根据请求头
`Accept-Language` 按权重协商语言，并在响应中返回 `Content-Language` 和
`Vary: Accept-Language`。机器可读的错误 `code` 不随语言变化。

例如：

```bash
curl -H "Accept-Language: en-US" http://localhost:3000/api/v1/users
```

未提供可匹配语言时使用 `DEFAULT_LOCALE`，默认值为 `zh-CN`。

## 数据库命名规范

业务表统一使用 `bus_` 前缀，例如 `bus_users`；系统及基础设施表统一使用
`sys_` 前缀，例如 `sys_outbox`。约束和索引名称基于完整表名生成。SQLx 自有
迁移记录表 `_sqlx_migrations` 是明确例外，不做重命名。详细规则见
`trade-web/migrations/README.md`。

用户资料保存在 `bus_users`，密码登录凭据保存在 `bus_user_credentials`，通过
`user_id` 一对一关联。每张应用表都使用独立的 `id` 主键，不使用数据库外键，
关联完整性由应用事务维护。
