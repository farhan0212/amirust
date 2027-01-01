//! Aturan pencocokan order (market/limit/stop/stop-limit) dan pembatasan
//! volume/partial fill. Modul murni tanpa state; dipakai engine single-symbol
//! dan portofolio.

use ab_core::{Bar, OrderType, Side};

/// Harga dasar (sebelum slippage) saat order dapat terisi pada `bar`.
/// `fallback` adalah harga market (open/close sesuai timing engine).
pub fn match_price(
    side: Side,
    order_type: OrderType,
    limit: Option<f64>,
    stop: Option<f64>,
    bar: &Bar,
    fallback: f64,
) -> Option<f64> {
    match order_type {
        OrderType::Market => {
            if fallback.is_finite() && fallback > 0.0 {
                Some(fallback)
            } else {
                None
            }
        }
        OrderType::Limit => {
            let limit = limit?;
            if !(limit.is_finite() && limit > 0.0) {
                return None;
            }
            match side {
                Side::Buy => {
                    if bar.low.is_finite() && bar.low <= limit {
                        // Gap di bawah limit -> isi di open (price improvement).
                        Some(if bar.open.is_finite() && bar.open < limit { bar.open } else { limit })
                    } else {
                        None
                    }
                }
                Side::Sell => {
                    if bar.high.is_finite() && bar.high >= limit {
                        Some(if bar.open.is_finite() && bar.open > limit { bar.open } else { limit })
                    } else {
                        None
                    }
                }
            }
        }
        OrderType::Stop => {
            let stop = stop?;
            if !(stop.is_finite() && stop > 0.0) {
                return None;
            }
            match side {
                Side::Buy => {
                    if bar.open.is_finite() && bar.open >= stop {
                        Some(bar.open)
                    } else if bar.high.is_finite() && bar.high >= stop {
                        Some(stop)
                    } else {
                        None
                    }
                }
                Side::Sell => {
                    if bar.open.is_finite() && bar.open <= stop {
                        Some(bar.open)
                    } else if bar.low.is_finite() && bar.low <= stop {
                        Some(stop)
                    } else {
                        None
                    }
                }
            }
        }
        OrderType::StopLimit => {
            let stop = stop?;
            let limit = limit?;
            if !(stop.is_finite() && stop > 0.0 && limit.is_finite() && limit > 0.0) {
                return None;
            }
            // Aturan konservatif (tanpa data tick): stop harus tersentuh, lalu
            // limit harus tersedia pada bar yang sama; gap melewati limit
            // membuat order tetap pending.
            match side {
                Side::Buy => {
                    let triggered = bar.high.is_finite() && bar.high >= stop;
                    if !triggered {
                        return None;
                    }
                    if bar.open.is_finite() && bar.open <= limit && bar.open >= stop {
                        Some(bar.open)
                    } else if bar.low.is_finite() && bar.low <= limit {
                        Some(limit)
                    } else {
                        None
                    }
                }
                Side::Sell => {
                    let triggered = bar.low.is_finite() && bar.low <= stop;
                    if !triggered {
                        return None;
                    }
                    if bar.open.is_finite() && bar.open >= limit && bar.open <= stop {
                        Some(bar.open)
                    } else if bar.high.is_finite() && bar.high >= limit {
                        Some(limit)
                    } else {
                        None
                    }
                }
            }
        }
    }
}

/// Hitung qty yang boleh terisi pada satu bar berdasarkan partisipasi volume
/// dan minimum fill. `qty_remaining` adalah sisa qty order (dibulatkan lot).
/// Mengembalikan 0 bila tidak ada fill yang valid.
pub fn fill_qty(
    qty_remaining: f64,
    bar_volume: f64,
    max_volume_pct: Option<f64>,
    min_fill_qty: Option<f64>,
    allow_partial: bool,
    lot: f64,
) -> f64 {
    if !(qty_remaining.is_finite() && qty_remaining > 0.0) || !(lot > 0.0) {
        return 0.0;
    }
    let mut allowed = qty_remaining;
    if let Some(pct) = max_volume_pct {
        if pct.is_finite() && pct > 0.0 && bar_volume.is_finite() && bar_volume > 0.0 {
            let cap = (bar_volume * pct / 100.0 / lot).floor() * lot;
            allowed = allowed.min(cap.max(0.0));
        }
    }
    if !allow_partial && allowed + 1e-9 < qty_remaining {
        return 0.0;
    }
    if let Some(min) = min_fill_qty {
        if min > 0.0 && allowed + 1e-9 < min {
            return 0.0;
        }
    }
    if allowed > 0.0 && lot > 1.0 {
        allowed = (allowed / lot).floor() * lot;
    }
    if allowed > 0.0 { allowed } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(o: f64, h: f64, l: f64, c: f64) -> Bar {
        Bar { ts: 0, open: o, high: h, low: l, close: c, volume: 10_000.0 }
    }

    #[test]
    fn limit_buy_fills_at_limit_or_open_on_gap() {
        let b = bar(100.0, 105.0, 95.0, 102.0);
        assert_eq!(match_price(Side::Buy, OrderType::Limit, Some(98.0), None, &b, 100.0), Some(98.0));
        let gap = bar(90.0, 95.0, 88.0, 92.0);
        assert_eq!(match_price(Side::Buy, OrderType::Limit, Some(98.0), None, &gap, 90.0), Some(90.0));
        assert_eq!(match_price(Side::Buy, OrderType::Limit, Some(94.0), None, &b, 100.0), None);
    }

    #[test]
    fn limit_sell_fills_at_limit_or_open_on_gap() {
        let b = bar(100.0, 105.0, 95.0, 102.0);
        assert_eq!(match_price(Side::Sell, OrderType::Limit, Some(104.0), None, &b, 100.0), Some(104.0));
        let gap = bar(110.0, 112.0, 108.0, 111.0);
        assert_eq!(match_price(Side::Sell, OrderType::Limit, Some(104.0), None, &gap, 110.0), Some(110.0));
        assert_eq!(match_price(Side::Sell, OrderType::Limit, Some(106.0), None, &b, 100.0), None);
    }

    #[test]
    fn stop_buy_gap_fills_at_open() {
        let b = bar(100.0, 105.0, 99.0, 104.0);
        assert_eq!(match_price(Side::Buy, OrderType::Stop, None, Some(103.0), &b, 100.0), Some(103.0));
        let gap = bar(108.0, 110.0, 107.0, 109.0);
        assert_eq!(match_price(Side::Buy, OrderType::Stop, None, Some(103.0), &gap, 108.0), Some(108.0));
    }

    #[test]
    fn stop_limit_needs_both_levels() {
        let b = bar(100.0, 105.0, 99.0, 104.0);
        // stop 103 kena, limit 101 tidak tersentuh (low 99? actually low 99 <=101 -> fills 101)
        assert_eq!(match_price(Side::Buy, OrderType::StopLimit, Some(101.0), Some(103.0), &b, 100.0), Some(101.0));
        let no_limit = bar(100.0, 105.0, 102.0, 104.0);
        assert_eq!(match_price(Side::Buy, OrderType::StopLimit, Some(101.0), Some(103.0), &no_limit, 100.0), None);
        let no_trigger = bar(100.0, 102.0, 99.0, 101.0);
        assert_eq!(match_price(Side::Buy, OrderType::StopLimit, Some(103.0), Some(104.0), &no_trigger, 100.0), None);
    }

    #[test]
    fn volume_cap_and_partial_fill() {
        // 10% dari volume 10.000 = 1.000 lembar; lot 100.
        let q = fill_qty(1_500.0, 10_000.0, Some(10.0), None, true, 100.0);
        assert_eq!(q, 1_000.0);
        let q2 = fill_qty(1_500.0, 10_000.0, Some(10.0), None, false, 100.0);
        assert_eq!(q2, 0.0);
        let q3 = fill_qty(500.0, 10_000.0, Some(10.0), None, true, 100.0);
        assert_eq!(q3, 500.0);
        let q4 = fill_qty(500.0, 10_000.0, None, Some(1_000.0), true, 100.0);
        assert_eq!(q4, 0.0);
    }
}
