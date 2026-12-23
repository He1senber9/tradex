//! 子账户收益历史时间桶划分与累计曲线构建。

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use rust_decimal::Decimal;

use trade_contract::models::exchange_account::{ExchangeProfitHistory, ExchangeProfitPoint};
use trade_domain::models::exchange_account::ExchangeProfitRange;

/// 计算指定范围的固定时间桶，返回每个桶的起始与结束时间。
pub(super) fn profit_buckets(
    range: ExchangeProfitRange,
    now: DateTime<Utc>,
) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
    match range {
        ExchangeProfitRange::Day => {
            let last = floor_hour(now);
            (0..24)
                .map(|index| {
                    let start = last - Duration::hours(23 - index);
                    (start, start + Duration::hours(1))
                })
                .collect()
        }
        ExchangeProfitRange::Week => {
            let last = floor_day(now);
            (0..7)
                .map(|index| {
                    let start = last - Duration::days(6 - index);
                    (start, start + Duration::days(1))
                })
                .collect()
        }
        ExchangeProfitRange::Month => {
            let last = floor_day(now);
            (0..30)
                .map(|index| {
                    let start = last - Duration::days(29 - index);
                    (start, start + Duration::days(1))
                })
                .collect()
        }
        ExchangeProfitRange::HalfYear => {
            let last = month_start(now);
            (0..6)
                .map(|index| {
                    let start = shift_months(last, index - 5);
                    let end = shift_months(start, 1);
                    (start, end)
                })
                .collect()
        }
        ExchangeProfitRange::Year => {
            let last = month_start(now);
            (0..12)
                .map(|index| {
                    let start = shift_months(last, index - 11);
                    let end = shift_months(start, 1);
                    (start, end)
                })
                .collect()
        }
    }
}

/// 将区间内的逐笔收益事件聚合成累计收益曲线。
pub(super) fn build_profit_history(
    exchange: &str,
    range: ExchangeProfitRange,
    buckets: &[(DateTime<Utc>, DateTime<Utc>)],
    mut events: Vec<(DateTime<Utc>, Decimal)>,
) -> ExchangeProfitHistory {
    events.sort_by_key(|(time, _)| *time);
    let mut cumulative = Decimal::ZERO;
    let mut event_index = 0;
    let mut points = Vec::with_capacity(buckets.len());
    for (start, end) in buckets {
        while event_index < events.len() && events[event_index].0 < *end {
            cumulative += events[event_index].1;
            event_index += 1;
        }
        points.push(ExchangeProfitPoint {
            timestamp: *start,
            profit: cumulative,
        });
    }
    ExchangeProfitHistory {
        exchange: exchange.to_owned(),
        range,
        points,
        total_profit: cumulative,
        updated_at: Utc::now(),
    }
}

fn floor_hour(now: DateTime<Utc>) -> DateTime<Utc> {
    let timestamp = now.timestamp();
    let floored = timestamp - timestamp.rem_euclid(3600);
    Utc.timestamp_opt(floored, 0).single().unwrap_or(now)
}

fn floor_day(now: DateTime<Utc>) -> DateTime<Utc> {
    let timestamp = now.timestamp();
    let floored = timestamp - timestamp.rem_euclid(86_400);
    Utc.timestamp_opt(floored, 0).single().unwrap_or(now)
}

fn month_start(now: DateTime<Utc>) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(now.year(), now.month(), 1, 0, 0, 0)
        .single()
        .unwrap_or(now)
}

fn shift_months(date: DateTime<Utc>, delta: i32) -> DateTime<Utc> {
    let total = date.year() * 12 + date.month0() as i32 + delta;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) as u32 + 1;
    Utc.with_ymd_and_hms(year, month, 1, 0, 0, 0)
        .single()
        .unwrap_or(date)
}

/// 将按日收益打点聚合成累计收益曲线。
pub(super) fn build_profit_history_from_daily(
    exchange: &str,
    range: ExchangeProfitRange,
    buckets: &[(DateTime<Utc>, DateTime<Utc>)],
    daily_points: &[(NaiveDate, Decimal)],
) -> ExchangeProfitHistory {
    let mut cumulative = Decimal::ZERO;
    let mut points = Vec::with_capacity(buckets.len());
    for (start, end) in buckets {
        let start_date = start.date_naive();
        let end_date = end.date_naive();
        for (date, profit) in daily_points {
            if *date >= start_date && *date < end_date {
                cumulative += *profit;
            }
        }
        points.push(ExchangeProfitPoint {
            timestamp: *start,
            profit: cumulative,
        });
    }
    ExchangeProfitHistory {
        exchange: exchange.to_owned(),
        range,
        points,
        total_profit: cumulative,
        updated_at: Utc::now(),
    }
}
