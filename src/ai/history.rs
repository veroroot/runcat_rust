//! AI 사용량 추이 기록과 소진 예측.
//!
//! 조회할 때마다 한도별 사용률을 시각과 함께 쌓아 두고,
//! 최근 1시간의 증가 속도로 "이 속도면 언제 100% 가 되는지" 계산한다.
//! 리셋 시각 전에 소진되지 않으면 예측을 보여 주지 않는다.

use std::collections::{HashMap, VecDeque};

use crate::state::ProviderUsage;

/// 기록 보관 기간 (가장 긴 표시 구간 5시간 + 여유)
const KEEP_SECS: i64 = 6 * 3600;
/// 한도당 최대 기록 수 (5분 간격이면 6시간에 72개)
const MAX_POINTS: usize = 200;
/// 속도를 계산할 최근 구간
const RATE_WINDOW_SECS: i64 = 60 * 60;
/// 이보다 짧은 구간으로는 예측하지 않는다 (조회 1~2번으로 튀는 값 방지)
const MIN_SPAN_SECS: i64 = 10 * 60;
/// 리셋 시각이 없는 한도는 이보다 먼 예측을 버린다
const MAX_FORECAST_SECS: i64 = 7 * 24 * 3600;

#[derive(Default)]
struct Series {
    reset_at: Option<i64>,
    points: VecDeque<(i64, f64)>,
}

#[derive(Default)]
pub struct UsageHistory {
    series: HashMap<String, Series>,
}

impl UsageHistory {
    /// 새 조회 결과를 기록하고, `usage.forecast` / `usage.trend` 를 채운다.
    pub fn record(&mut self, provider: &str, usage: &mut ProviderUsage, now: i64) {
        usage.forecast = vec![None; usage.bars.len()];
        usage.trend.clear();
        for (i, bar) in usage.bars.iter().enumerate() {
            let s = self.series.entry(format!("{provider}|{}", bar.label)).or_default();
            // 새 한도 창이거나 사용률이 눈에 띄게 줄었으면(리셋) 처음부터
            let dropped = s.points.back().is_some_and(|&(_, p)| bar.pct + 1.0 < p);
            if !crate::notify::same_window(s.reset_at, bar.reset_at) || dropped {
                s.points.clear();
            }
            s.reset_at = bar.reset_at;
            if s.points.back().is_none_or(|&(t, _)| t < now) {
                s.points.push_back((now, bar.pct));
            }
            while s.points.front().is_some_and(|&(t, _)| now - t > KEEP_SECS) || s.points.len() > MAX_POINTS {
                s.points.pop_front();
            }
            usage.forecast[i] = forecast(&s.points, bar.pct, bar.reset_at, now);
            if i == 0 {
                usage.trend = s.points.iter().copied().collect();
            }
        }
    }
}

/// 최근 증가 속도로 100% 도달 시각(unix 초)을 예측한다.
pub fn forecast(points: &VecDeque<(i64, f64)>, pct: f64, reset_at: Option<i64>, now: i64) -> Option<i64> {
    if pct >= 100.0 {
        return None;
    }
    let &(t0, p0) = points.iter().find(|(t, _)| now - t <= RATE_WINDOW_SECS)?;
    let span = now - t0;
    if span < MIN_SPAN_SECS {
        return None;
    }
    let rate = (pct - p0) / span as f64; // %/초
    if rate <= 0.0 {
        return None;
    }
    let eta = now + ((100.0 - pct) / rate).ceil() as i64;
    match reset_at {
        Some(r) if eta >= r => None,
        None if eta - now > MAX_FORECAST_SECS => None,
        _ => Some(eta),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::UsageBar;

    fn usage(pct: f64, reset: Option<i64>) -> ProviderUsage {
        ProviderUsage {
            bars: vec![UsageBar { label: "5h".into(), pct, reset_at: reset, extra: None }],
            ..Default::default()
        }
    }

    #[test]
    fn forecasts_when_running_out_before_reset() {
        let mut h = UsageHistory::default();
        let reset = Some(10_000);
        let mut u = usage(40.0, reset);
        h.record("Claude", &mut u, 0);
        assert_eq!(u.forecast, vec![None]); // 기록 1개
        let mut u = usage(60.0, reset);
        h.record("Claude", &mut u, 1_200); // 20분에 20% → 1%/분
        assert_eq!(u.forecast, vec![Some(1_200 + 40 * 60)]);
        assert_eq!(u.trend.len(), 2);
    }

    #[test]
    fn no_forecast_if_reset_comes_first_or_flat() {
        let mut h = UsageHistory::default();
        let mut u = usage(10.0, Some(2_000));
        h.record("Codex", &mut u, 0);
        let mut u = usage(12.0, Some(2_000));
        h.record("Codex", &mut u, 1_200);
        assert_eq!(u.forecast, vec![None]); // 리셋이 먼저
        let mut u = usage(12.0, Some(2_000));
        h.record("Codex", &mut u, 1_500);
        assert_eq!(u.forecast, vec![None]); // 증가 없음
    }

    #[test]
    fn new_window_clears_history() {
        let mut h = UsageHistory::default();
        let mut u = usage(90.0, Some(1_000));
        h.record("Claude", &mut u, 0);
        let mut u = usage(5.0, Some(20_000));
        h.record("Claude", &mut u, 1_500);
        assert_eq!(u.trend, vec![(1_500, 5.0)]);
    }

    #[test]
    fn short_span_is_ignored() {
        let mut pts = VecDeque::new();
        pts.push_back((0, 10.0));
        assert_eq!(forecast(&pts, 50.0, None, 300), None);
    }
}
