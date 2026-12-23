//! 交易所网络延迟探测。
//!
//! 并发访问各交易所公开只读接口，记录是否可达与往返延迟；单个交易所超时
//! 不会阻塞其他交易所的结果。

use std::time::Instant;

use chrono::Utc;
use futures::future::{BoxFuture, join_all};

use trade_contract::models::market::{ExchangeLatency, ExchangeLatencyList};

use super::proxy::ExchangeHttpClient;

/// 交易所延迟探测数据源抽象。
pub trait ExchangeLatencyProbe: Send + Sync {
    /// 并发探测全部交易所并返回结果列表。
    fn probe(&self) -> BoxFuture<'_, ExchangeLatencyList>;
}

/// 待探测的交易所公开接口。
struct ProbeEndpoint {
    exchange: &'static str,
    name: &'static str,
    url: &'static str,
}

const ENDPOINTS: &[ProbeEndpoint] = &[
    ProbeEndpoint {
        exchange: "binance",
        name: "币安 Binance",
        url: "https://data-api.binance.vision/api/v3/ping",
    },
    ProbeEndpoint {
        exchange: "okx",
        name: "OKX",
        url: "https://www.okx.com/api/v5/public/time",
    },
    ProbeEndpoint {
        exchange: "bybit",
        name: "Bybit",
        url: "https://api.bybit.com/v5/market/time",
    },
    ProbeEndpoint {
        exchange: "coinbase",
        name: "Coinbase",
        url: "https://api.exchange.coinbase.com/time",
    },
    ProbeEndpoint {
        exchange: "kraken",
        name: "Kraken",
        url: "https://api.kraken.com/0/public/Time",
    },
];

/// 基于 HTTP 请求的交易所延迟探测器。
pub struct HttpExchangeLatencyProbe {
    client: ExchangeHttpClient,
}

impl HttpExchangeLatencyProbe {
    /// 使用给定阻塞客户端创建探测器。
    pub fn new(client: ExchangeHttpClient) -> Self {
        Self { client }
    }
}

impl ExchangeLatencyProbe for HttpExchangeLatencyProbe {
    fn probe(&self) -> BoxFuture<'_, ExchangeLatencyList> {
        Box::pin(async move {
            let requests = ENDPOINTS.iter().map(|endpoint| async move {
                let started = Instant::now();
                let reachable = match self.client.client().get(endpoint.url).send().await {
                    Ok(response) => response.status().is_success(),
                    Err(_) => false,
                };
                ExchangeLatency {
                    exchange: endpoint.exchange.to_owned(),
                    name: endpoint.name.to_owned(),
                    reachable,
                    latency_ms: reachable.then(|| started.elapsed().as_millis() as u64),
                    checked_at: Utc::now(),
                }
            });
            ExchangeLatencyList {
                items: join_all(requests).await,
                updated_at: Utc::now(),
            }
        })
    }
}

/// 空探测器，用于不需要延迟探测的测试场景。
pub struct EmptyExchangeLatencyProbe;

impl ExchangeLatencyProbe for EmptyExchangeLatencyProbe {
    fn probe(&self) -> BoxFuture<'_, ExchangeLatencyList> {
        Box::pin(async move {
            ExchangeLatencyList {
                items: Vec::new(),
                updated_at: Utc::now(),
            }
        })
    }
}
