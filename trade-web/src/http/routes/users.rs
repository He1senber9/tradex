//! `/api/v1` 用户资源路由。

use axum::{Router, routing::get};

use crate::{http::handlers::user_handler, state::AppState};

/// 构建用户资源路由树。
///
/// 返回类型中的 `AppState` 表示该 Router 尚未绑定状态，最终由 crate 根模块的
/// `with_state` 统一注入。Axum 0.8 路径参数使用 `{id}` 语法。
pub fn router() -> Router<AppState> {
    Router::new()
        // 集合资源同时支持查询和创建。
        .route(
            "/users",
            get(user_handler::list_users).post(user_handler::create_user),
        )
        // 单项资源支持查询、局部更新和软删除。
        .route(
            "/users/{id}",
            get(user_handler::get_user_by_id)
                .patch(user_handler::update_user)
                .delete(user_handler::delete_user),
        )
}
