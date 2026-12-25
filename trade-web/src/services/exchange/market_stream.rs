//! 币安现货公开行情的 WebSocket 流与内存快照缓存。
//!
//! 直连 `data-stream.binance.vision`（公开行情域名，不走 HTTP 代理），把
//! ticker、盘口与 K 线更新写入内存缓存；连接不可用时调用方回退到 REST 数据源。

use std::{
    collections::{HashMap, HashSet},
    str::FromStr as _,
    sync::{
        Arc, Mutex as StdMutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use chrono::{DateTime, Utc};
use futures::{SinkExt as _, StreamExt as _};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpStream,
    sync::mpsc,
};
use tokio_tungstenite::tungstenite::Message;

use trade_contract::models::market::{ExchangeOrderBook, ExchangeOrderBookLevel, ExchangeTicker};
use trade_domain::models::market::{ExchangeKline, KlineInterval};

use super::{BINANCE_EXCHANGE, proxy::ExchangeProxyState};

/// 价格与涨跌幅保留的小数位数，与 REST 行情一致。
const AMOUNT_SCALE: u32 = 4;
/// 成交量、委托数量保留的小数位数。
const QUANTITY_SCALE: u32 = 8;
/// 缓存最多保留的 K 线根数（与交易所单次最大查询上限一致）。
const MAX_CACHED_KLINES: usize = 1000;
/// 流式盘口仅提供 20 档部分深度。
const STREAM_DEPTH_LEVELS: usize = 20;
/// 重连退避的初始与最大间隔。
const RECONNECT_MIN: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);

/// 缓存的 24 小时行情快照。
struct CachedTicker {
    price: Decimal,
    change_percent: Decimal,
    updated_at: DateTime<Utc>,
}

/// 缓存的盘口快照。
struct CachedDepth {
    last_update_id: i64,
    bids: Vec<ExchangeOrderBookLevel>,
    asks: Vec<ExchangeOrderBookLevel>,
    updated_at: DateTime<Utc>,
}

/// 连接管理器与请求线程共享的可变状态。
#[derive(Default)]
struct StreamState {
    tickers: RwLock<HashMap<String, CachedTicker>>,
    depths: RwLock<HashMap<String, CachedDepth>>,
    klines: RwLock<HashMap<(String, KlineInterval), Vec<ExchangeKline>>>,
    connected: AtomicBool,
}

impl StreamState {
    fn clear(&self) {
        if let Ok(mut tickers) = self.tickers.write() {
            tickers.clear();
        }
        if let Ok(mut depths) = self.depths.write() {
            depths.clear();
        }
        if let Ok(mut klines) = self.klines.write() {
            klines.clear();
        }
    }
}

enum StreamCommand {
    Subscribe(String),
}

/// 币安现货公开行情流句柄，可在多个请求任务间共享。
#[derive(Clone)]
pub(super) struct BinanceSpotStream {
    url: String,
    state: Arc<StreamState>,
    desired: Arc<StdMutex<HashSet<String>>>,
    command_tx: mpsc::UnboundedSender<StreamCommand>,
    proxy: Arc<ExchangeProxyState>,
}

impl BinanceSpotStream {
    /// 启动后台连接任务；连接与重连在独立 tokio 任务中完成。
    pub(super) fn spawn(url: &str, proxy: Arc<ExchangeProxyState>) -> Self {
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let stream = Self {
            url: url.to_owned(),
            state: Arc::new(StreamState::default()),
            desired: Arc::new(StdMutex::new(HashSet::new())),
            command_tx,
            proxy,
        };
        let manager = stream.clone();
        tokio::spawn(async move { manager.run(command_rx).await });
        stream
    }

    /// 读取缓存的行情；未连接或尚无数据时返回 `None` 以回退 REST。
    pub(super) fn ticker(&self, symbol: &str) -> Option<ExchangeTicker> {
        if !self.is_connected() {
            return None;
        }
        let pair = pair_key(symbol);
        let tickers = self.state.tickers.read().ok()?;
        let cached = tickers.get(&pair)?;
        Some(ExchangeTicker {
            exchange: BINANCE_EXCHANGE.to_owned(),
            symbol: symbol.to_owned(),
            price: cached.price,
            change_percent: cached.change_percent,
            updated_at: cached.updated_at,
        })
    }

    /// 读取缓存的盘口；仅支持 20 档以内，数据缺失时返回 `None`。
    pub(super) fn depth(&self, symbol: &str, limit: u32) -> Option<ExchangeOrderBook> {
        if !self.is_connected() {
            return None;
        }
        let limit = usize::try_from(limit).ok()?;
        if limit == 0 || limit > STREAM_DEPTH_LEVELS {
            return None;
        }
        let pair = pair_key(symbol);
        let depths = self.state.depths.read().ok()?;
        let cached = depths.get(&pair)?;
        Some(ExchangeOrderBook {
            exchange: BINANCE_EXCHANGE.to_owned(),
            symbol: symbol.to_owned(),
            last_update_id: cached.last_update_id,
            bids: cached.bids.iter().take(limit).cloned().collect(),
            asks: cached.asks.iter().take(limit).cloned().collect(),
            updated_at: cached.updated_at,
        })
    }

    /// 读取缓存的 K 线；缓存数量不足请求上限时返回 `None` 以回退 REST 补齐。
    pub(super) fn klines(
        &self,
        symbol: &str,
        interval: KlineInterval,
        limit: u32,
    ) -> Option<Vec<ExchangeKline>> {
        if !self.is_connected() {
            return None;
        }
        let limit = usize::try_from(limit).ok()?;
        if limit == 0 {
            return None;
        }
        let key = (pair_key(symbol), interval);
        let klines = self.state.klines.read().ok()?;
        let list = klines.get(&key)?;
        if list.len() < limit {
            return None;
        }
        let start = list.len() - limit;
        Some(list[start..].to_vec())
    }

    /// 用 REST 返回的历史 K 线初始化缓存。
    pub(super) fn seed_klines(
        &self,
        symbol: &str,
        interval: KlineInterval,
        items: &[ExchangeKline],
    ) {
        let key = (pair_key(symbol), interval);
        let mut list = items.to_vec();
        if list.len() > MAX_CACHED_KLINES {
            let overflow = list.len() - MAX_CACHED_KLINES;
            list.drain(0..overflow);
        }
        if let Ok(mut klines) = self.state.klines.write() {
            klines.insert(key, list);
        }
    }

    /// 订阅 24 小时行情流。
    pub(super) fn subscribe_ticker(&self, symbol: &str) {
        self.subscribe(format!("{}@ticker", pair_key(symbol)));
    }

    /// 订阅 20 档、100ms 推送的部分深度流。
    pub(super) fn subscribe_depth(&self, symbol: &str) {
        self.subscribe(format!("{}@depth20@100ms", pair_key(symbol)));
    }

    /// 订阅 K 线流。
    pub(super) fn subscribe_kline(&self, symbol: &str, interval: KlineInterval) {
        self.subscribe(kline_stream_name(symbol, interval));
    }

    fn is_connected(&self) -> bool {
        self.state.connected.load(Ordering::Relaxed)
    }

    fn subscribe(&self, stream: String) {
        let inserted = {
            let mut desired = self
                .desired
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            desired.insert(stream.clone())
        };
        if inserted {
            let _ = self.command_tx.send(StreamCommand::Subscribe(stream));
        }
    }

    /// 当前网络路径标识：直连或某个代理地址，变化时需要重建连接。
    fn proxy_mode(&self) -> String {
        if self.proxy.enabled() {
            format!("proxy:{}", self.proxy.url())
        } else {
            "direct".to_owned()
        }
    }

    /// 连接、重连与消息分发主循环。
    async fn run(self, mut command_rx: mpsc::UnboundedReceiver<StreamCommand>) {
        let mut backoff = RECONNECT_MIN;
        loop {
            let mode = self.proxy_mode();
            let Some((host, port)) = websocket_target(&self.url) else {
                tracing::warn!(url = %self.url, "unsupported binance stream url");
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(RECONNECT_MAX);
                continue;
            };
            let stream = if self.proxy.enabled() {
                match connect_via_proxy(&self.proxy.url(), &host, port).await {
                    Ok(stream) => Some(stream),
                    Err(error) => {
                        tracing::warn!(error = %error, "binance stream proxy connect failed");
                        None
                    }
                }
            } else {
                match TcpStream::connect((host.as_str(), port)).await {
                    Ok(stream) => Some(stream),
                    Err(error) => {
                        tracing::warn!(error = %error, "binance stream direct connect failed");
                        None
                    }
                }
            };
            let Some(stream) = stream else {
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(RECONNECT_MAX);
                continue;
            };
            match tokio_tungstenite::client_async_tls_with_config(
                self.url.as_str(),
                stream,
                None,
                None,
            )
            .await
            {
                Ok((mut socket, _)) => {
                    tracing::info!(url = %self.url, mode = %mode, "binance spot market stream connected");
                    self.state.connected.store(true, Ordering::Relaxed);
                    backoff = RECONNECT_MIN;
                    let mut active: HashSet<String> = {
                        let desired = self
                            .desired
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        desired.iter().cloned().collect()
                    };
                    if !active.is_empty() {
                        let names: Vec<String> = active.iter().cloned().collect();
                        if let Err(error) = send_subscribe(&mut socket, &names).await {
                            tracing::warn!(error = %error, "binance spot market stream subscribe failed");
                            self.state.connected.store(false, Ordering::Relaxed);
                            self.state.clear();
                            tokio::time::sleep(backoff).await;
                            backoff = (backoff * 2).min(RECONNECT_MAX);
                            continue;
                        }
                    }
                    let result = self
                        .pump(&mut socket, &mut command_rx, &mut active, &mode)
                        .await;
                    self.state.connected.store(false, Ordering::Relaxed);
                    self.state.clear();
                    tracing::warn!(error = ?result, "binance spot market stream disconnected");
                }
                Err(error) => {
                    tracing::warn!(error = %error, "binance spot market stream connect failed");
                }
            }
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(RECONNECT_MAX);
        }
    }

    /// 处理一条连接上的下行消息与新订阅命令。
    async fn pump(
        &self,
        socket: &mut tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        command_rx: &mut mpsc::UnboundedReceiver<StreamCommand>,
        active: &mut HashSet<String>,
        mode: &str,
    ) -> Result<(), String> {
        let mut proxy_check = tokio::time::interval(Duration::from_millis(500));
        proxy_check.tick().await;
        loop {
            tokio::select! {
                _ = proxy_check.tick() => {
                    if self.proxy_mode() != mode {
                        return Ok(());
                    }
                }
                message = socket.next() => {
                    match message {
                        Some(Ok(Message::Text(text))) => self.handle_text(text.as_str()),
                        Some(Ok(Message::Binary(bytes))) => {
                            if let Ok(text) = String::from_utf8(bytes.to_vec()) {
                                self.handle_text(&text);
                            }
                        }
                        Some(Ok(Message::Ping(payload))) => {
                            socket
                                .send(Message::Pong(payload))
                                .await
                                .map_err(|error| error.to_string())?;
                        }
                        Some(Ok(Message::Close(_))) | None => return Ok(()),
                        Some(Ok(_)) => {}
                        Some(Err(error)) => return Err(error.to_string()),
                    }
                }
                command = command_rx.recv() => {
                    match command {
                        Some(StreamCommand::Subscribe(stream)) => {
                            if active.insert(stream.clone()) {
                                send_subscribe(socket, std::slice::from_ref(&stream))
                                    .await
                                    .map_err(|error| error.to_string())?;
                            }
                        }
                        None => return Ok(()),
                    }
                }
            }
        }
    }

    /// 解析一条 combined stream 消息并更新对应缓存。
    fn handle_text(&self, text: &str) {
        let Ok(payload) = serde_json::from_str::<Value>(text) else {
            return;
        };
        let Some(stream) = payload.get("stream").and_then(Value::as_str) else {
            return;
        };
        let Some(data) = payload.get("data") else {
            return;
        };
        let Some((pair, suffix)) = stream.split_once('@') else {
            return;
        };
        let pair = pair.to_ascii_lowercase();
        if suffix == "ticker" {
            if let Some(ticker) = parse_ticker(data)
                && let Ok(mut tickers) = self.state.tickers.write()
            {
                tickers.insert(pair, ticker);
            }
        } else if suffix.starts_with("depth") {
            if let Some(depth) = parse_depth(data)
                && let Ok(mut depths) = self.state.depths.write()
            {
                depths.insert(pair, depth);
            }
        } else if let Some(interval) = kline_stream_interval(suffix)
            && let Some(kline) = parse_kline(data)
            && let Ok(mut klines) = self.state.klines.write()
            && let Some(list) = klines.get_mut(&(pair, interval))
        {
            apply_kline_update(list, kline);
        }
    }
}

/// 生成币安组合流的 K 线订阅名。
fn kline_stream_name(symbol: &str, interval: KlineInterval) -> String {
    format!("{}@kline_{}", pair_key(symbol), interval.as_str())
}

/// 从组合流后缀（`kline_<interval>`）解析 K 线周期。
fn kline_stream_interval(suffix: &str) -> Option<KlineInterval> {
    suffix
        .strip_prefix("kline_")
        .and_then(|raw| KlineInterval::from_str(raw).ok())
}

/// 解析 WebSocket URL 中的主机与端口。
fn websocket_target(url: &str) -> Option<(String, u16)> {
    let (rest, default_port) = if let Some(rest) = url.strip_prefix("wss://") {
        (rest, 443)
    } else {
        (url.strip_prefix("ws://")?, 80)
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return None;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => Some((host.to_owned(), port.parse().ok()?)),
        None => Some((authority.to_owned(), default_port)),
    }
}

/// 通过 HTTP 代理建立到目标主机的 CONNECT 隧道。
async fn connect_via_proxy(proxy_url: &str, host: &str, port: u16) -> Result<TcpStream, String> {
    let trimmed = proxy_url.trim();
    let Some(rest) = trimmed.strip_prefix("http://") else {
        return Err(format!("unsupported websocket proxy url: {proxy_url}"));
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    if authority.is_empty() {
        return Err("empty proxy address".to_owned());
    }
    let (proxy_host, proxy_port) = match authority.rsplit_once(':') {
        Some((host, port)) => (
            host,
            port.parse::<u16>().map_err(|error| error.to_string())?,
        ),
        None => (authority, 80),
    };
    let mut stream = TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|error| format!("proxy connect failed: {error}"))?;
    let _ = stream.set_nodelay(true);
    let target = format!("{host}:{port}");
    let request = format!(
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Connection: Keep-Alive\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|error| format!("proxy CONNECT write failed: {error}"))?;
    let mut response = Vec::with_capacity(256);
    let mut byte = [0_u8; 1];
    loop {
        let read = stream
            .read(&mut byte)
            .await
            .map_err(|error| format!("proxy CONNECT read failed: {error}"))?;
        if read == 0 {
            return Err("proxy closed connection during CONNECT".to_owned());
        }
        response.push(byte[0]);
        if response.len() > 8192 {
            return Err("proxy CONNECT response too large".to_owned());
        }
        if response.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let response_text = String::from_utf8_lossy(&response);
    let status_line = response_text.lines().next().unwrap_or_default();
    if !status_line.contains(" 200") {
        return Err(format!("proxy CONNECT rejected: {status_line}"));
    }
    Ok(stream)
}

/// 向币安发送 SUBSCRIBE 控制帧。
async fn send_subscribe(
    socket: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    streams: &[String],
) -> Result<(), tokio_tungstenite::tungstenite::Error> {
    let payload = json!({
        "method": "SUBSCRIBE",
        "params": streams,
        "id": 1,
    });
    socket.send(Message::Text(payload.to_string().into())).await
}

/// 把规范化交易代码转换为流名称使用的交易对小写形式。
fn pair_key(symbol: &str) -> String {
    symbol.replace('-', "").to_ascii_lowercase()
}

/// 解析 `@ticker` 事件中的最新价与 24 小时涨跌幅。
fn parse_ticker(data: &Value) -> Option<CachedTicker> {
    let price = parse_decimal_field(data, "c", AMOUNT_SCALE)?;
    let change_percent = parse_decimal_field(data, "P", AMOUNT_SCALE)?;
    let updated_at = data
        .get("E")
        .and_then(Value::as_i64)
        .and_then(DateTime::from_timestamp_millis)
        .unwrap_or_else(Utc::now);
    Some(CachedTicker {
        price,
        change_percent,
        updated_at,
    })
}

/// 解析部分深度流快照（`lastUpdateId` / `bids` / `asks`）。
fn parse_depth(data: &Value) -> Option<CachedDepth> {
    let last_update_id = data.get("lastUpdateId").and_then(Value::as_i64)?;
    let bids = parse_depth_side(data.get("bids")?)?;
    let asks = parse_depth_side(data.get("asks")?)?;
    Some(CachedDepth {
        last_update_id,
        bids,
        asks,
        updated_at: Utc::now(),
    })
}

/// 解析 K 线流事件中的 `k` 对象。
fn parse_kline(data: &Value) -> Option<ExchangeKline> {
    let k = data.get("k")?;
    let open_time_ms = k.get("t").and_then(Value::as_i64)?;
    let open_time = DateTime::from_timestamp_millis(open_time_ms)?;
    Some(ExchangeKline {
        open_time,
        open: parse_decimal_field(k, "o", AMOUNT_SCALE)?,
        high: parse_decimal_field(k, "h", AMOUNT_SCALE)?,
        low: parse_decimal_field(k, "l", AMOUNT_SCALE)?,
        close: parse_decimal_field(k, "c", AMOUNT_SCALE)?,
        volume: parse_decimal_field(k, "v", QUANTITY_SCALE)?,
    })
}

/// 用最新 K 线更新缓存：同一开盘时间覆盖最后一根，新开盘时间追加并裁剪。
fn apply_kline_update(list: &mut Vec<ExchangeKline>, kline: ExchangeKline) {
    let Some(last) = list.last_mut() else {
        list.push(kline);
        return;
    };
    if kline.open_time == last.open_time {
        *last = kline;
    } else if kline.open_time > last.open_time {
        list.push(kline);
        if list.len() > MAX_CACHED_KLINES {
            let overflow = list.len() - MAX_CACHED_KLINES;
            list.drain(0..overflow);
        }
    }
}

fn parse_depth_side(raw: &Value) -> Option<Vec<ExchangeOrderBookLevel>> {
    let rows = raw.as_array()?;
    rows.iter()
        .map(|row| {
            let pair = row.as_array()?;
            let price = pair.first()?.as_str()?;
            let quantity = pair.get(1)?.as_str()?;
            Some(ExchangeOrderBookLevel {
                price: parse_scaled(price, AMOUNT_SCALE)?,
                quantity: parse_scaled(quantity, QUANTITY_SCALE)?,
            })
        })
        .collect()
}

fn parse_decimal_field(value: &Value, field: &str, scale: u32) -> Option<Decimal> {
    let raw = value.get(field)?.as_str()?;
    parse_scaled(raw, scale)
}

fn parse_scaled(raw: &str, scale: u32) -> Option<Decimal> {
    Decimal::from_str(raw.trim())
        .ok()
        .map(|value| value.round_dp(scale))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone as _, Utc};
    use serde_json::json;

    use super::{
        apply_kline_update, kline_stream_interval, kline_stream_name, pair_key, parse_depth,
        parse_kline, parse_ticker, websocket_target,
    };
    use trade_domain::models::market::{ExchangeKline, KlineInterval};

    #[test]
    fn pair_key_normalizes_symbol() {
        assert_eq!(pair_key("BTC-USDT"), "btcusdt");
        assert_eq!(pair_key("btcusdt"), "btcusdt");
    }

    #[test]
    fn kline_stream_names_and_interval_parsing_cover_all_periods() {
        let cases = [
            (KlineInterval::OneMinute, "1m"),
            (KlineInterval::FiveMinutes, "5m"),
            (KlineInterval::FifteenMinutes, "15m"),
            (KlineInterval::OneHour, "1h"),
            (KlineInterval::FourHours, "4h"),
            (KlineInterval::OneDay, "1d"),
        ];
        for (interval, raw) in cases {
            assert_eq!(
                kline_stream_name("BTC-USDT", interval),
                format!("btcusdt@kline_{raw}")
            );
            let suffix = format!("kline_{raw}");
            assert_eq!(kline_stream_interval(&suffix), Some(interval));
        }
        assert_eq!(kline_stream_interval("ticker"), None);
        assert_eq!(kline_stream_interval("kline_2h"), None);
    }

    #[test]
    fn parses_websocket_target() {
        assert_eq!(
            websocket_target("wss://data-stream.binance.vision/stream"),
            Some(("data-stream.binance.vision".to_owned(), 443))
        );
        assert_eq!(
            websocket_target("ws://127.0.0.1:8080/stream"),
            Some(("127.0.0.1".to_owned(), 8080))
        );
        assert_eq!(websocket_target("https://example.com"), None);
    }

    #[test]
    fn parses_ticker_stream_payload() {
        let data = json!({
            "e": "24hrTicker",
            "E": 1_700_000_000_000_i64,
            "s": "BTCUSDT",
            "c": "46368.61000000",
            "P": "1.23450000"
        });
        let ticker = parse_ticker(&data).expect("ticker parses");
        assert_eq!(ticker.price, "46368.61".parse().unwrap());
        assert_eq!(ticker.change_percent, "1.2345".parse().unwrap());
        assert_eq!(ticker.updated_at.timestamp(), 1_700_000_000);
    }

    #[test]
    fn parses_partial_depth_payload() {
        let data = json!({
            "lastUpdateId": 42,
            "bids": [["46368.61000000", "1.50000000"]],
            "asks": [["46368.62000000", "2.00000000"]]
        });
        let depth = parse_depth(&data).expect("depth parses");
        assert_eq!(depth.last_update_id, 42);
        assert_eq!(depth.bids.len(), 1);
        assert_eq!(depth.bids[0].price, "46368.61".parse().unwrap());
        assert_eq!(depth.bids[0].quantity, "1.5".parse().unwrap());
        assert_eq!(depth.asks[0].quantity, "2".parse().unwrap());
    }

    #[test]
    fn parses_kline_stream_payload() {
        let data = json!({
            "e": "kline",
            "E": 1_700_000_000_000_i64,
            "s": "BTCUSDT",
            "k": {
                "t": 1_699_999_700_000_i64,
                "T": 1_699_999_759_999_i64,
                "i": "1m",
                "o": "46000.00",
                "c": "46100.00",
                "h": "46200.00",
                "l": "45900.00",
                "v": "12.34500000",
                "x": false
            }
        });
        let kline = parse_kline(&data).expect("kline parses");
        assert_eq!(
            kline.open_time,
            Utc.timestamp_millis_opt(1_699_999_700_000).unwrap()
        );
        assert_eq!(kline.open, "46000".parse().unwrap());
        assert_eq!(kline.close, "46100".parse().unwrap());
        assert_eq!(kline.high, "46200".parse().unwrap());
        assert_eq!(kline.low, "45900".parse().unwrap());
        assert_eq!(kline.volume, "12.345".parse().unwrap());
    }

    #[test]
    fn kline_update_replaces_and_appends() {
        let open_time = Utc.timestamp_millis_opt(1_699_999_700_000).unwrap();
        let first = ExchangeKline {
            open_time,
            open: "1".parse().unwrap(),
            high: "1".parse().unwrap(),
            low: "1".parse().unwrap(),
            close: "1".parse().unwrap(),
            volume: "1".parse().unwrap(),
        };
        let mut list = vec![first.clone()];
        let mut updated = first.clone();
        updated.close = "2".parse().unwrap();
        apply_kline_update(&mut list, updated);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].close, "2".parse().unwrap());

        let next = ExchangeKline {
            open_time: open_time + chrono::Duration::minutes(1),
            open: "2".parse().unwrap(),
            high: "2".parse().unwrap(),
            low: "2".parse().unwrap(),
            close: "2".parse().unwrap(),
            volume: "2".parse().unwrap(),
        };
        apply_kline_update(&mut list, next);
        assert_eq!(list.len(), 2);
        // 保持接口可用：确认周期辅助方法存在。
        assert_eq!(KlineInterval::OneMinute.as_str(), "1m");
    }

    #[tokio::test]
    #[ignore = "requires network access to data-stream.binance.vision"]
    async fn streams_live_binance_spot_data() {
        let proxy = Arc::new(super::ExchangeProxyState::new(
            false,
            "http://127.0.0.1:7897".to_owned(),
        ));
        let stream =
            super::BinanceSpotStream::spawn("wss://data-stream.binance.vision/stream", proxy);
        stream.subscribe_ticker("BTC-USDT");
        stream.subscribe_depth("BTC-USDT");
        stream.seed_klines("BTC-USDT", KlineInterval::OneMinute, &[]);
        stream.subscribe_kline("BTC-USDT", KlineInterval::OneMinute);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let ticker = stream.ticker("BTC-USDT");
            let depth = stream.depth("BTC-USDT", 20);
            let klines = stream.klines("BTC-USDT", KlineInterval::OneMinute, 1);
            if ticker.is_some() && depth.is_some() && klines.is_some() {
                println!("ticker={:?}", ticker.unwrap().price);
                println!("depth bids={}", depth.unwrap().bids.len());
                println!("kline close={:?}", klines.unwrap()[0].close);
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "timed out waiting for binance stream data"
            );
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
    }
}
