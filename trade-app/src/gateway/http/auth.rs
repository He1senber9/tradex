//! 认证领域网关实现。

use trade_contract::models::{
    auth::{LoginRequest, LoginResponse},
    user::UserResponse,
};

use crate::gateway::{AuthGateway, GatewayError};

use super::HttpGateway;

impl AuthGateway for HttpGateway {
    fn login(&self, request: LoginRequest) -> Result<LoginResponse, GatewayError> {
        self.post_public("/auth/login", &request, 200)
    }

    fn current_user(&self) -> Result<UserResponse, GatewayError> {
        self.get("/auth/me")
    }

    fn logout(&self) -> Result<(), GatewayError> {
        let response = self
            .authed(self.client.post(self.url("/auth/logout")))
            .send()
            .map_err(|error| GatewayError::Network(error.to_string()))?;
        Self::check(response, 204)?;
        Ok(())
    }
}
