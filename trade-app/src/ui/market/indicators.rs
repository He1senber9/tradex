//! 技术指标计算：指数移动平均、MACD 与 RSI。
//!
//! 指标只依赖 K 线收盘价序列，与绘制和网络完全解耦。

use trade_domain::models::market::ExchangeKline;

use super::chart::kline_price;

/// MACD(12, 26, 9) 计算结果，与输入 K 线一一对应。
#[derive(Debug, Clone, Default)]
pub(super) struct MacdSeries {
    pub(super) dif: Vec<f32>,
    pub(super) dea: Vec<f32>,
    pub(super) histogram: Vec<f32>,
}

impl MacdSeries {
    /// 按标准 MACD(12, 26, 9) 计算 DIF、DEA 与柱状图。
    pub(super) fn from_klines(items: &[ExchangeKline]) -> Self {
        let closes: Vec<f32> = items.iter().map(|kline| kline_price(kline.close)).collect();
        if closes.is_empty() {
            return Self::default();
        }
        let fast = ema(&closes, 12);
        let slow = ema(&closes, 26);
        let dif: Vec<f32> = fast
            .iter()
            .zip(&slow)
            .map(|(fast, slow)| finite_or_zero(fast - slow))
            .collect();
        let dea = ema(&dif, 9);
        let histogram: Vec<f32> = dif
            .iter()
            .zip(&dea)
            .map(|(dif, dea)| finite_or_zero((dif - dea) * 2.0))
            .collect();
        Self {
            dif,
            dea,
            histogram,
        }
    }

    pub(super) fn len(&self) -> usize {
        self.dif.len()
    }
}

/// RSI(14) 计算结果，与输入 K 线一一对应。
#[derive(Debug, Clone, Default)]
pub(super) struct RsiSeries {
    pub(super) values: Vec<f32>,
}

impl RsiSeries {
    /// 按标准 RSI(14) 计算相对强弱指标，平滑方式为 Wilder 平滑。
    pub(super) fn from_klines(items: &[ExchangeKline]) -> Self {
        let closes: Vec<f32> = items.iter().map(|kline| kline_price(kline.close)).collect();
        Self::from_closes(&closes, 14)
    }

    fn from_closes(closes: &[f32], period: usize) -> Self {
        if closes.is_empty() {
            return Self::default();
        }
        if period == 0 {
            return Self {
                values: vec![50.0; closes.len()],
            };
        }
        let mut values = Vec::with_capacity(closes.len());
        // 第一根 K 线没有涨跌幅，按中性值处理。
        values.push(50.0);
        let mut avg_gain = 0.0_f32;
        let mut avg_loss = 0.0_f32;
        for index in 1..closes.len() {
            let previous = finite_or_zero(closes[index - 1]);
            let current = finite_or_zero(closes[index]);
            let change = finite_or_zero(current - previous);
            let gain = change.max(0.0);
            let loss = (-change).max(0.0);
            if index <= period {
                // 预热阶段样本不足，按已有变化量的简单平均逐步累积。
                let count = index as f32;
                avg_gain = finite_or_zero(avg_gain + (gain - avg_gain) / count);
                avg_loss = finite_or_zero(avg_loss + (loss - avg_loss) / count);
            } else {
                let period = period as f32;
                avg_gain = finite_or_zero((avg_gain * (period - 1.0) + gain) / period);
                avg_loss = finite_or_zero((avg_loss * (period - 1.0) + loss) / period);
            }
            values.push(rsi_value(avg_gain, avg_loss));
        }
        Self { values }
    }

    pub(super) fn len(&self) -> usize {
        self.values.len()
    }
}

fn rsi_value(avg_gain: f32, avg_loss: f32) -> f32 {
    if avg_gain <= 0.0 && avg_loss <= 0.0 {
        return 50.0;
    }
    if avg_loss <= 0.0 {
        return 100.0;
    }
    let rs = avg_gain / avg_loss;
    if !rs.is_finite() {
        return 100.0;
    }
    100.0 - 100.0 / (1.0 + rs)
}

/// 计算指数移动平均，首值使用第一个样本初始化。
fn ema(values: &[f32], period: usize) -> Vec<f32> {
    if values.is_empty() || period == 0 {
        return Vec::new();
    }
    let alpha = 2.0 / (period as f32 + 1.0);
    let mut result = Vec::with_capacity(values.len());
    let mut previous = finite_or_zero(values[0]);
    for (index, value) in values.iter().copied().enumerate() {
        let value = finite_or_zero(value);
        if index == 0 {
            previous = value;
        } else {
            previous = finite_or_zero(alpha * value + (1.0 - alpha) * previous);
        }
        result.push(previous);
    }
    result
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use rust_decimal::Decimal;

    use super::{MacdSeries, RsiSeries, ema};
    use trade_domain::models::market::ExchangeKline;

    fn kline(close: &str) -> ExchangeKline {
        let value = close.parse::<Decimal>().expect("valid decimal");
        let open_time = DateTime::from_timestamp(1_766_044_800, 0).expect("valid timestamp");
        ExchangeKline {
            open_time,
            open: value,
            high: value,
            low: value,
            close: value,
            volume: Decimal::ONE,
        }
    }

    #[test]
    fn ema_of_constant_series_is_constant() {
        let values = vec![10.0; 5];
        let result = ema(&values, 3);
        assert_eq!(result.len(), 5);
        assert!(result.iter().all(|value| (value - 10.0).abs() < 1e-6));
    }

    #[test]
    fn macd_of_constant_prices_is_zero() {
        let items: Vec<_> = (0..40).map(|_| kline("100")).collect();
        let macd = MacdSeries::from_klines(&items);
        assert_eq!(macd.len(), 40);
        assert!(macd.dif.iter().all(|value| value.abs() < 1e-4));
        assert!(macd.dea.iter().all(|value| value.abs() < 1e-4));
        assert!(macd.histogram.iter().all(|value| value.abs() < 1e-4));
    }

    #[test]
    fn uptrend_produces_positive_dif() {
        let items: Vec<_> = (1..=40)
            .map(|index| kline(&format!("{}", 100 + index)))
            .collect();
        let macd = MacdSeries::from_klines(&items);
        assert!(*macd.dif.last().expect("non-empty") > 0.0);
    }

    #[test]
    fn rsi_of_constant_prices_is_neutral() {
        let items: Vec<_> = (0..40).map(|_| kline("100")).collect();
        let rsi = RsiSeries::from_klines(&items);
        assert_eq!(rsi.len(), 40);
        assert!(rsi.values.iter().all(|value| (value - 50.0).abs() < 1e-4));
    }

    #[test]
    fn indicators_stay_finite_for_extreme_or_non_finite_inputs() {
        let max = "79228162514264337593543950335".parse::<Decimal>().unwrap();
        let min = "-79228162514264337593543950335".parse::<Decimal>().unwrap();
        let items: Vec<_> = (0..40)
            .map(|index| {
                let value = if index % 2 == 0 { max } else { min };
                ExchangeKline {
                    open_time: DateTime::from_timestamp(1_766_044_800 + index * 60, 0).unwrap(),
                    open: value,
                    high: value,
                    low: value,
                    close: value,
                    volume: Decimal::ONE,
                }
            })
            .collect();
        let macd = MacdSeries::from_klines(&items);
        let rsi = RsiSeries::from_klines(&items);
        assert!(macd.dif.iter().all(|value| value.is_finite()));
        assert!(macd.dea.iter().all(|value| value.is_finite()));
        assert!(macd.histogram.iter().all(|value| value.is_finite()));
        assert!(rsi.values.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn rsi_extremes_for_monotonic_trends() {
        let up: Vec<_> = (1..=40)
            .map(|index| kline(&format!("{}", 100 + index)))
            .collect();
        let up_rsi = RsiSeries::from_klines(&up);
        assert!((*up_rsi.values.last().expect("non-empty") - 100.0).abs() < 1e-4);

        let down: Vec<_> = (1..=40)
            .map(|index| kline(&format!("{}", 200 - index)))
            .collect();
        let down_rsi = RsiSeries::from_klines(&down);
        assert!(*down_rsi.values.last().expect("non-empty") < 1e-4);
    }
}
