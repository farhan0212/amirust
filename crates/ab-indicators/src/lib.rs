//! Pustaka indikator teknikal vektor (kolumnar). Nilai warmup = NaN.

pub fn sma(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    let mut sum = 0.0;
    let mut nan_count = 0usize;
    for i in 0..n {
        let v = src[i];
        if v.is_nan() {
            nan_count += 1;
        } else {
            sum += v;
        }
        if i >= period {
            let old = src[i - period];
            if old.is_nan() {
                nan_count -= 1;
            } else {
                sum -= old;
            }
        }
        if i + 1 >= period && nan_count == 0 {
            out[i] = sum / period as f64;
        }
    }
    out
}

/// EMA dengan seed SMA pada nilai valid ke-`period`.
pub fn ema(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    // cari indeks valid pertama
    let Some(start) = src.iter().position(|v| v.is_finite()) else {
        return out;
    };
    let slice = &src[start..];
    let m = slice.len();
    if m < period {
        return out;
    }
    let k = 2.0 / (period as f64 + 1.0);
    let seed: f64 = slice[..period].iter().sum::<f64>() / period as f64;
    out[start + period - 1] = seed;
    let mut prev = seed;
    for i in period..m {
        let v = slice[i];
        if !v.is_finite() {
            prev = f64::NAN;
            continue;
        }
        if prev.is_nan() {
            // setelah NaN, tunggu `period` nilai valid lagi
            let seed2: f64 = slice[i..i + period].iter().sum::<f64>() / period as f64;
            // fallback sederhana: pakai nilai sekarang
            prev = seed2 * 0.0 + v;
        } else {
            prev = v * k + prev * (1.0 - k);
        }
        out[start + i] = prev;
    }
    out
}

/// RSI Wilder.
pub fn rsi(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return out;
    }
    let mut gain_sum = 0.0;
    let mut loss_sum = 0.0;
    for i in 1..=period {
        let ch = src[i] - src[i - 1];
        if ch >= 0.0 {
            gain_sum += ch;
        } else {
            loss_sum -= ch;
        }
    }
    let mut avg_gain = gain_sum / period as f64;
    let mut avg_loss = loss_sum / period as f64;
    out[period] = rsi_value(avg_gain, avg_loss);
    for i in (period + 1)..n {
        let ch = src[i] - src[i - 1];
        let (g, l) = if ch >= 0.0 { (ch, 0.0) } else { (0.0, -ch) };
        avg_gain = (avg_gain * (period as f64 - 1.0) + g) / period as f64;
        avg_loss = (avg_loss * (period as f64 - 1.0) + l) / period as f64;
        out[i] = rsi_value(avg_gain, avg_loss);
    }
    out
}

fn rsi_value(avg_gain: f64, avg_loss: f64) -> f64 {
    if avg_loss == 0.0 {
        100.0
    } else {
        100.0 - 100.0 / (1.0 + avg_gain / avg_loss)
    }
}

/// Average True Range (Wilder).
pub fn atr(high: &[f64], low: &[f64], close: &[f64], period: usize) -> Vec<f64> {
    let n = close.len().min(high.len()).min(low.len());
    let mut out = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return out;
    }
    let mut tr = vec![0.0; n];
    tr[0] = high[0] - low[0];
    for i in 1..n {
        let h = high[i] - low[i];
        let a = (high[i] - close[i - 1]).abs();
        let b = (low[i] - close[i - 1]).abs();
        tr[i] = h.max(a).max(b);
    }
    let mut sum = 0.0;
    for i in 1..=period {
        sum += tr[i];
    }
    let mut prev = sum / period as f64;
    out[period] = prev;
    for i in (period + 1)..n {
        prev = (prev * (period as f64 - 1.0) + tr[i]) / period as f64;
        out[i] = prev;
    }
    out
}

/// MACD: (line, signal, histogram).
pub fn macd(close: &[f64], fast: usize, slow: usize, signal_period: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = close.len();
    let ef = ema(close, fast);
    let es = ema(close, slow);
    let line: Vec<f64> = (0..n)
        .map(|i| {
            if ef[i].is_finite() && es[i].is_finite() {
                ef[i] - es[i]
            } else {
                f64::NAN
            }
        })
        .collect();
    let signal = ema(&line, signal_period);
    let hist: Vec<f64> = (0..n)
        .map(|i| {
            if line[i].is_finite() && signal[i].is_finite() {
                line[i] - signal[i]
            } else {
                f64::NAN
            }
        })
        .collect();
    (line, signal, hist)
}

/// Highest high dalam jendela `period` terakhir (termasuk bar saat ini).
pub fn hhv(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    for i in 0..n {
        if i + 1 < period {
            continue;
        }
        let mut mx = f64::NEG_INFINITY;
        let mut ok = true;
        for j in (i + 1 - period)..=i {
            let v = src[j];
            if v.is_nan() {
                ok = false;
                break;
            }
            if v > mx {
                mx = v;
            }
        }
        if ok {
            out[i] = mx;
        }
    }
    out
}

/// Lowest low dalam jendela `period` terakhir (termasuk bar saat ini).
pub fn llv(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    for i in 0..n {
        if i + 1 < period {
            continue;
        }
        let mut mn = f64::INFINITY;
        let mut ok = true;
        for j in (i + 1 - period)..=i {
            let v = src[j];
            if v.is_nan() {
                ok = false;
                break;
            }
            if v < mn {
                mn = v;
            }
        }
        if ok {
            out[i] = mn;
        }
    }
    out
}

/// Rolling standard deviation populasi.
pub fn stddev(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    let mean = sma(src, period);
    for i in 0..n {
        if i + 1 < period || !mean[i].is_finite() {
            continue;
        }
        let m = mean[i];
        let mut acc = 0.0;
        for j in (i + 1 - period)..=i {
            let d = src[j] - m;
            acc += d * d;
        }
        out[i] = (acc / period as f64).sqrt();
    }
    out
}

/// True saat `a` memotong ke atas `b` pada bar ini.
pub fn cross_up(a: &[f64], b: &[f64]) -> Vec<bool> {
    let n = a.len().min(b.len());
    let mut out = vec![false; n];
    for i in 1..n {
        if a[i].is_finite() && b[i].is_finite() && a[i - 1].is_finite() && b[i - 1].is_finite() {
            out[i] = a[i - 1] <= b[i - 1] && a[i] > b[i];
        }
    }
    out
}

/// True saat `a` memotong ke bawah `b` pada bar ini.
pub fn cross_down(a: &[f64], b: &[f64]) -> Vec<bool> {
    let n = a.len().min(b.len());
    let mut out = vec![false; n];
    for i in 1..n {
        if a[i].is_finite() && b[i].is_finite() && a[i - 1].is_finite() && b[i - 1].is_finite() {
            out[i] = a[i - 1] >= b[i - 1] && a[i] < b[i];
        }
    }
    out
}

/// Geser deret ke kanan sebesar `shift` bar (nilai masa lalu). `Ref(x, n)`.
pub fn shift(src: &[f64], shift: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in shift..n {
        out[i] = src[i - shift];
    }
    out
}

// ---------------------------------------------------------------------------
// Indikator tambahan (Fase 2 AFL)
// ---------------------------------------------------------------------------

/// Weighted Moving Average (linear weights 1..period).
pub fn wma(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    let denom = (period as f64) * (period as f64 + 1.0) / 2.0;
    for i in 0..n {
        if i + 1 < period {
            continue;
        }
        let start = i + 1 - period;
        let mut acc = 0.0;
        let mut ok = true;
        for (k, j) in (start..=i).enumerate() {
            let v = src[j];
            if !v.is_finite() {
                ok = false;
                break;
            }
            acc += v * (k as f64 + 1.0);
        }
        if ok {
            out[i] = acc / denom;
        }
    }
    out
}

/// Wilder smoothing (seed = SMA periode pertama, lalu `prev + (x - prev)/period`).
pub fn wilder(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    let Some(start) = src.iter().position(|v| v.is_finite()) else {
        return out;
    };
    let m = n - start;
    if m < period {
        return out;
    }
    let seed: f64 = src[start..start + period].iter().sum::<f64>() / period as f64;
    let mut prev = seed;
    out[start + period - 1] = prev;
    for i in (start + period)..n {
        let v = src[i];
        if !v.is_finite() {
            out[i] = f64::NAN;
            prev = f64::NAN;
            continue;
        }
        if prev.is_nan() {
            prev = v;
        } else {
            prev = prev + (v - prev) / period as f64;
        }
        out[i] = prev;
    }
    out
}

/// Double Exponential Moving Average: 2*EMA - EMA(EMA).
pub fn dema(src: &[f64], period: usize) -> Vec<f64> {
    let e1 = ema(src, period);
    let e2 = ema(&e1, period);
    (0..src.len())
        .map(|i| {
            if e1[i].is_finite() && e2[i].is_finite() {
                2.0 * e1[i] - e2[i]
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Triple Exponential Moving Average: 3*EMA - 3*EMA(EMA) + EMA^3.
pub fn tema(src: &[f64], period: usize) -> Vec<f64> {
    let e1 = ema(src, period);
    let e2 = ema(&e1, period);
    let e3 = ema(&e2, period);
    (0..src.len())
        .map(|i| {
            if e1[i].is_finite() && e2[i].is_finite() && e3[i].is_finite() {
                3.0 * e1[i] - 3.0 * e2[i] + e3[i]
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Rate of change dalam persen: (x[i] - x[i-n]) / x[i-n] * 100.
pub fn roc(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 {
        return out;
    }
    for i in period..n {
        let prev = src[i - period];
        if src[i].is_finite() && prev.is_finite() && prev != 0.0 {
            out[i] = (src[i] - prev) / prev * 100.0;
        }
    }
    out
}

/// Momentum: x[i] - x[i-n].
pub fn mom(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in period..n {
        if src[i].is_finite() && src[i - period].is_finite() {
            out[i] = src[i] - src[i - period];
        }
    }
    out
}

/// Commodity Channel Index atas deret `src` (biasanya typical price).
pub fn cci(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    let mean = sma(src, period);
    for i in 0..n {
        if i + 1 < period || !mean[i].is_finite() {
            continue;
        }
        let start = i + 1 - period;
        let mut dev = 0.0;
        let mut ok = true;
        for j in start..=i {
            if !src[j].is_finite() {
                ok = false;
                break;
            }
            dev += (src[j] - mean[i]).abs();
        }
        if !ok {
            continue;
        }
        let md = dev / period as f64;
        if md > 0.0 {
            out[i] = (src[i] - mean[i]) / (0.015 * md);
        } else {
            out[i] = 0.0;
        }
    }
    out
}

/// Stochastic %K mentah: (C - LLV(L, k)) / (HHV(H, k) - LLV(L, k)) * 100.
pub fn stoch_raw(high: &[f64], low: &[f64], close: &[f64], period: usize) -> Vec<f64> {
    let n = close.len().min(high.len()).min(low.len());
    let hh = hhv(&high[..n], period);
    let ll = llv(&low[..n], period);
    (0..n)
        .map(|i| {
            if hh[i].is_finite() && ll[i].is_finite() && close[i].is_finite() && hh[i] != ll[i] {
                (close[i] - ll[i]) / (hh[i] - ll[i]) * 100.0
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Stochastic %K dengan smoothing SMA.
pub fn stoch_k(high: &[f64], low: &[f64], close: &[f64], period: usize, smooth: usize) -> Vec<f64> {
    let raw = stoch_raw(high, low, close, period);
    if smooth <= 1 {
        raw
    } else {
        sma(&raw, smooth)
    }
}

/// Stochastic %D = SMA(%K, dperiod).
pub fn stoch_d(
    high: &[f64],
    low: &[f64],
    close: &[f64],
    period: usize,
    smooth: usize,
    dperiod: usize,
) -> Vec<f64> {
    let k = stoch_k(high, low, close, period, smooth);
    sma(&k, dperiod)
}

/// Average Directional Index: (adx, +DI, -DI), Wilder smoothing.
pub fn adx(high: &[f64], low: &[f64], close: &[f64], period: usize) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = close.len().min(high.len()).min(low.len());
    let mut out_adx = vec![f64::NAN; n];
    let mut out_pdi = vec![f64::NAN; n];
    let mut out_mdi = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return (out_adx, out_pdi, out_mdi);
    }
    let mut tr = vec![0.0; n];
    let mut plus_dm = vec![0.0; n];
    let mut minus_dm = vec![0.0; n];
    tr[0] = high[0] - low[0];
    for i in 1..n {
        let up = high[i] - high[i - 1];
        let down = low[i - 1] - low[i];
        plus_dm[i] = if up > down && up > 0.0 { up } else { 0.0 };
        minus_dm[i] = if down > up && down > 0.0 { down } else { 0.0 };
        let h = high[i] - low[i];
        let a = (high[i] - close[i - 1]).abs();
        let b = (low[i] - close[i - 1]).abs();
        tr[i] = h.max(a).max(b);
    }
    let mut str_ = 0.0;
    let mut sp = 0.0;
    let mut sm = 0.0;
    for i in 1..=period {
        str_ += tr[i];
        sp += plus_dm[i];
        sm += minus_dm[i];
    }
    let p = period as f64;
    let mut dx_vals: Vec<f64> = Vec::new();
    let pdi_at = |sp: f64, str_: f64| if str_ > 0.0 { 100.0 * sp / str_ } else { 0.0 };
    let mut pdi = pdi_at(sp, str_);
    let mut mdi = pdi_at(sm, str_);
    if str_ > 0.0 {
        out_pdi[period] = pdi;
        out_mdi[period] = mdi;
    }
    let mut dx = if pdi + mdi > 0.0 {
        100.0 * (pdi - mdi).abs() / (pdi + mdi)
    } else {
        0.0
    };
    dx_vals.push(dx);
    for i in (period + 1)..n {
        str_ = str_ - str_ / p + tr[i];
        sp = sp - sp / p + plus_dm[i];
        sm = sm - sm / p + minus_dm[i];
        pdi = pdi_at(sp, str_);
        mdi = pdi_at(sm, str_);
        if str_ > 0.0 {
            out_pdi[i] = pdi;
            out_mdi[i] = mdi;
        }
        dx = if pdi + mdi > 0.0 {
            100.0 * (pdi - mdi).abs() / (pdi + mdi)
        } else {
            0.0
        };
        dx_vals.push(dx);
        if dx_vals.len() == period {
            let seed: f64 = dx_vals.iter().sum::<f64>() / p;
            out_adx[i] = seed;
        } else if dx_vals.len() > period {
            let prev = out_adx[i - 1];
            if prev.is_finite() {
                out_adx[i] = (prev * (p - 1.0) + dx) / p;
            }
        }
    }
    (out_adx, out_pdi, out_mdi)
}

/// Money Flow Index berbasis typical price dan volume.
pub fn mfi(high: &[f64], low: &[f64], close: &[f64], volume: &[f64], period: usize) -> Vec<f64> {
    let n = close.len().min(high.len()).min(low.len()).min(volume.len());
    let mut out = vec![f64::NAN; n];
    if period == 0 || n <= period {
        return out;
    }
    let tp: Vec<f64> = (0..n).map(|i| (high[i] + low[i] + close[i]) / 3.0).collect();
    let mut pos = vec![0.0; n];
    let mut neg = vec![0.0; n];
    for i in 1..n {
        if !tp[i].is_finite() || !tp[i - 1].is_finite() {
            continue;
        }
        let flow = tp[i] * volume[i];
        if tp[i] > tp[i - 1] {
            pos[i] = flow;
        } else if tp[i] < tp[i - 1] {
            neg[i] = flow;
        }
    }
    let mut pos_sum: f64 = pos[1..=period].iter().sum();
    let mut neg_sum: f64 = neg[1..=period].iter().sum();
    for i in period..n {
        if i > period {
            pos_sum += pos[i] - pos[i - period];
            neg_sum += neg[i] - neg[i - period];
        }
        out[i] = if neg_sum == 0.0 {
            if pos_sum == 0.0 { f64::NAN } else { 100.0 }
        } else {
            100.0 - 100.0 / (1.0 + pos_sum / neg_sum)
        };
    }
    out
}

/// On-Balance Volume (mulai dari 0).
pub fn obv(close: &[f64], volume: &[f64]) -> Vec<f64> {
    let n = close.len().min(volume.len());
    let mut out = vec![f64::NAN; n];
    if n == 0 {
        return out;
    }
    let mut acc = 0.0;
    out[0] = 0.0;
    for i in 1..n {
        if close[i].is_finite() && close[i - 1].is_finite() {
            if close[i] > close[i - 1] {
                acc += volume[i];
            } else if close[i] < close[i - 1] {
                acc -= volume[i];
            }
        }
        out[i] = acc;
    }
    out
}

/// TRIX: rate of change (%) dari triple EMA.
pub fn trix(src: &[f64], period: usize) -> Vec<f64> {
    let e1 = ema(src, period);
    let e2 = ema(&e1, period);
    let e3 = ema(&e2, period);
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    for i in 1..n {
        if e3[i].is_finite() && e3[i - 1].is_finite() && e3[i - 1] != 0.0 {
            out[i] = (e3[i] - e3[i - 1]) / e3[i - 1] * 100.0;
        }
    }
    out
}

/// Williams %R (rentang -100..0).
pub fn williams_r(high: &[f64], low: &[f64], close: &[f64], period: usize) -> Vec<f64> {
    let n = close.len().min(high.len()).min(low.len());
    let hh = hhv(&high[..n], period);
    let ll = llv(&low[..n], period);
    (0..n)
        .map(|i| {
            if hh[i].is_finite() && ll[i].is_finite() && close[i].is_finite() && hh[i] != ll[i] {
                (hh[i] - close[i]) / (hh[i] - ll[i]) * -100.0
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// Bollinger Bands: (upper, middle, lower).
pub fn bollinger(src: &[f64], period: usize, mult: f64) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let mid = sma(src, period);
    let sd = stddev(src, period);
    let n = src.len();
    let (mut up, mut lo) = (vec![f64::NAN; n], vec![f64::NAN; n]);
    for i in 0..n {
        if mid[i].is_finite() && sd[i].is_finite() {
            up[i] = mid[i] + mult * sd[i];
            lo[i] = mid[i] - mult * sd[i];
        }
    }
    (up, mid, lo)
}

/// Jumlah bergulir `period` bar.
pub fn sum(src: &[f64], period: usize) -> Vec<f64> {
    let n = src.len();
    let mut out = vec![f64::NAN; n];
    if period == 0 || n == 0 {
        return out;
    }
    let mut acc = 0.0;
    let mut nan_count = 0usize;
    for i in 0..n {
        if src[i].is_nan() {
            nan_count += 1;
        } else {
            acc += src[i];
        }
        if i >= period {
            let old = src[i - period];
            if old.is_nan() {
                nan_count -= 1;
            } else {
                acc -= old;
            }
        }
        if i + 1 >= period && nan_count == 0 {
            out[i] = acc;
        }
    }
    out
}

/// Jumlah kumulatif (NaN dianggap 0, output NaN bila input NaN).
pub fn cum(src: &[f64]) -> Vec<f64> {
    let mut acc = 0.0;
    src.iter()
        .map(|v| {
            if v.is_finite() {
                acc += v;
                acc
            } else {
                f64::NAN
            }
        })
        .collect()
}

/// ValueWhen(cond, src, n): nilai `src` pada kemunculan `cond` ke-n dari belakang (termasuk bar ini).
pub fn value_when(cond: &[f64], src: &[f64], nth: usize) -> Vec<f64> {
    let n = src.len().min(cond.len());
    let mut out = vec![f64::NAN; n];
    if nth == 0 {
        return out;
    }
    let mut occ: Vec<usize> = Vec::new();
    for i in 0..n {
        if cond[i].is_finite() && cond[i] != 0.0 {
            occ.push(i);
        }
        if occ.len() >= nth {
            let j = occ[occ.len() - nth];
            out[i] = src[j];
        }
    }
    out
}

/// BarsSince(cond): jumlah bar sejak `cond` terakhir bernilai benar (0 pada bar itu).
pub fn bars_since(cond: &[f64]) -> Vec<f64> {
    let n = cond.len();
    let mut out = vec![f64::NAN; n];
    let mut last: Option<usize> = None;
    for i in 0..n {
        if cond[i].is_finite() && cond[i] != 0.0 {
            last = Some(i);
        }
        if let Some(j) = last {
            out[i] = (i - j) as f64;
        }
    }
    out
}

/// HighestSince(cond, src, n): nilai tertinggi `src` sejak kemunculan `cond` ke-n dari belakang.
pub fn highest_since(cond: &[f64], src: &[f64], nth: usize) -> Vec<f64> {
    let n = src.len().min(cond.len());
    let mut out = vec![f64::NAN; n];
    if nth == 0 {
        return out;
    }
    let mut occ: Vec<usize> = Vec::new();
    for i in 0..n {
        if cond[i].is_finite() && cond[i] != 0.0 {
            occ.push(i);
        }
        if occ.len() >= nth {
            let j = occ[occ.len() - nth];
            let mut mx = f64::NEG_INFINITY;
            let mut ok = true;
            for v in &src[j..=i] {
                if v.is_nan() {
                    ok = false;
                    break;
                }
                if *v > mx {
                    mx = *v;
                }
            }
            if ok {
                out[i] = mx;
            }
        }
    }
    out
}

/// LowestSince(cond, src, n).
pub fn lowest_since(cond: &[f64], src: &[f64], nth: usize) -> Vec<f64> {
    let n = src.len().min(cond.len());
    let mut out = vec![f64::NAN; n];
    if nth == 0 {
        return out;
    }
    let mut occ: Vec<usize> = Vec::new();
    for i in 0..n {
        if cond[i].is_finite() && cond[i] != 0.0 {
            occ.push(i);
        }
        if occ.len() >= nth {
            let j = occ[occ.len() - nth];
            let mut mn = f64::INFINITY;
            let mut ok = true;
            for v in &src[j..=i] {
                if v.is_nan() {
                    ok = false;
                    break;
                }
                if *v < mn {
                    mn = *v;
                }
            }
            if ok {
                out[i] = mn;
            }
        }
    }
    out
}

/// ExRem(signal, exit): buang sinyal berulang sampai `exit` benar.
pub fn ex_rem(signal: &[f64], exit: &[f64]) -> Vec<f64> {
    let n = signal.len().min(exit.len());
    let mut out = vec![0.0; n];
    let mut in_trade = false;
    for i in 0..n {
        let s = signal[i].is_finite() && signal[i] != 0.0;
        let e = exit[i].is_finite() && exit[i] != 0.0;
        if in_trade {
            if e {
                in_trade = false;
            }
        } else if s {
            out[i] = 1.0;
            in_trade = true;
        }
    }
    out
}

/// Flip(start, end): 1 sejak `start` benar sampai `end` benar (bar `end` = 0).
pub fn flip(start: &[f64], end: &[f64]) -> Vec<f64> {
    let n = start.len().min(end.len());
    let mut out = vec![0.0; n];
    let mut on = false;
    for i in 0..n {
        let s = start[i].is_finite() && start[i] != 0.0;
        let e = end[i].is_finite() && end[i] != 0.0;
        if s {
            on = true;
        }
        if e {
            on = false;
        }
        out[i] = if on { 1.0 } else { 0.0 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "got {a}, expected {b}");
    }

    #[test]
    fn wma_dema_tema_basic() {
        let x = [1.0, 2.0, 3.0, 4.0];
        let w = wma(&x, 2);
        assert!(w[0].is_nan());
        approx(w[1], (1.0 * 1.0 + 2.0 * 2.0) / 3.0);
        approx(w[2], (2.0 + 6.0) / 3.0);
        let d = dema(&x, 2);
        assert!(d[0].is_nan() && d[1].is_nan());
        assert!(d[2].is_finite() && d[3].is_finite());
        let t = tema(&x, 2);
        assert!(t[3].is_finite());
    }

    #[test]
    fn roc_mom_sum_cum() {
        let x = [10.0, 11.0, 12.0, 13.0];
        let r = roc(&x, 1);
        assert!(r[0].is_nan());
        approx(r[1], 10.0);
        let m = mom(&x, 2);
        assert!(m[1].is_nan());
        approx(m[2], 2.0);
        let s = sum(&x, 2);
        assert!(s[0].is_nan());
        approx(s[1], 21.0);
        approx(s[2], 23.0);
        let c = cum(&[1.0, 2.0, 3.0]);
        assert_eq!(c, vec![1.0, 3.0, 6.0]);
    }

    #[test]
    fn stochastic_and_williams() {
        let h = [10.0, 11.0, 12.0, 13.0];
        let l = [8.0, 9.0, 10.0, 11.0];
        let c = [9.0, 10.5, 11.5, 12.5];
        let k = stoch_k(&h, &l, &c, 2, 1);
        assert!(k[0].is_nan());
        approx(k[1], (10.5 - 8.0) / (11.0 - 8.0) * 100.0);
        let d = stoch_d(&h, &l, &c, 2, 1, 2);
        assert!(d[2].is_finite());
        let wr = williams_r(&h, &l, &c, 2);
        assert!(wr[0].is_nan());
        assert!(wr[3] <= 0.0 && wr[3] >= -100.0);
    }

    #[test]
    fn adx_and_mfi() {
        let n = 40;
        let h: Vec<f64> = (0..n).map(|i| 10.0 + i as f64 * 0.5 + 1.0).collect();
        let l: Vec<f64> = (0..n).map(|i| 10.0 + i as f64 * 0.5 - 1.0).collect();
        let c: Vec<f64> = (0..n).map(|i| 10.0 + i as f64 * 0.5).collect();
        let v = vec![1000.0; n];
        let (a, pdi, mdi) = adx(&h, &l, &c, 14);
        assert!(pdi[n - 1] > mdi[n - 1]);
        assert!(a[n - 1].is_finite() && a[n - 1] > 0.0);
        let f = mfi(&h, &l, &c, &v, 14);
        assert!(f[n - 1].is_finite() && f[n - 1] > 50.0);
    }

    #[test]
    fn obv_trix_bollinger() {
        let c = [10.0, 11.0, 10.5, 12.0];
        let v = [100.0, 200.0, 300.0, 400.0];
        let o = obv(&c, &v);
        assert_eq!(o[0], 0.0);
        assert_eq!(o[1], 200.0);
        assert_eq!(o[2], -100.0);
        let c8 = [10.0, 11.0, 10.5, 12.0, 12.5, 13.0, 12.8, 13.5];
        let t = trix(&c8, 2);
        assert!(t[3].is_nan());
        assert!(t[7].is_finite());
        let (up, mid, lo) = bollinger(&c, 2, 2.0);
        assert!(up[3] > mid[3] && mid[3] > lo[3]);
    }

    #[test]
    fn since_and_value_when() {
        let cond = [0.0, 1.0, 0.0, 0.0, 1.0];
        let src = [1.0, 2.0, 3.0, 4.0, 5.0];
        let vw = value_when(&cond, &src, 1);
        assert!(vw[0].is_nan());
        assert_eq!(&vw[1..], &[2.0, 2.0, 2.0, 5.0]);
        let bs = bars_since(&cond);
        assert!(bs[0].is_nan());
        assert_eq!(&bs[1..], &[0.0, 1.0, 2.0, 0.0]);
        let hs = highest_since(&cond, &src, 1);
        assert_eq!(&hs[1..], &[2.0, 3.0, 4.0, 5.0]);
        let ls = lowest_since(&cond, &src, 1);
        assert_eq!(&ls[1..], &[2.0, 2.0, 2.0, 5.0]);
    }

    #[test]
    fn ex_rem_and_flip() {
        let sig = [1.0, 1.0, 0.0, 1.0, 1.0, 0.0];
        let exit = [0.0, 0.0, 0.0, 1.0, 0.0, 1.0];
        assert_eq!(ex_rem(&sig, &exit), vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        let start = [0.0, 1.0, 0.0, 0.0, 1.0];
        let end = [0.0, 0.0, 0.0, 1.0, 0.0];
        let f = flip(&start, &end);
        assert_eq!(f, vec![0.0, 1.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn sma_basic() {
        let x = [1.0, 2.0, 3.0, 4.0];
        let s = sma(&x, 2);
        assert!(s[0].is_nan());
        assert_eq!(s[1], 1.5);
        assert_eq!(s[2], 2.5);
        assert_eq!(s[3], 3.5);
    }

    #[test]
    fn ema_seed_and_step() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        let e = ema(&x, 3);
        assert!(e[0].is_nan() && e[1].is_nan());
        assert_eq!(e[2], 2.0);
        assert!((e[3] - 3.0).abs() < 1e-12);
        assert!((e[4] - 4.0).abs() < 1e-12);
    }

    #[test]
    fn rsi_all_up_is_100() {
        let x: Vec<f64> = (0..20).map(|i| i as f64 + 1.0).collect();
        let r = rsi(&x, 14);
        assert!(r[13].is_nan());
        assert_eq!(r[14], 100.0);
    }

    #[test]
    fn atr_constant_range() {
        let n = 20;
        let high = vec![11.0; n];
        let low = vec![9.0; n];
        let close = vec![10.0; n];
        let a = atr(&high, &low, &close, 14);
        assert!(a[13].is_nan());
        assert!((a[14] - 2.0).abs() < 1e-9);
        assert!((a[19] - 2.0).abs() < 1e-9);
    }

    #[test]
    fn cross_and_shift() {
        let a = [1.0, 2.0, 3.0, 1.0];
        let b = [2.0, 2.0, 2.0, 2.0];
        assert_eq!(cross_up(&a, &b), vec![false, false, true, false]);
        assert_eq!(cross_down(&a, &b), vec![false, false, false, true]);
        let s = shift(&a, 1);
        assert!(s[0].is_nan());
        assert_eq!(s[1], 1.0);
    }

    #[test]
    fn hhv_llv_stddev() {
        let x = [1.0, 3.0, 2.0, 5.0];
        let h = hhv(&x, 2);
        assert_eq!(&h[1..], &[3.0, 3.0, 5.0]);
        let l = llv(&x, 2);
        assert_eq!(&l[1..], &[1.0, 2.0, 2.0]);
        let sd = stddev(&x, 2);
        assert!((sd[1] - 1.0).abs() < 1e-12);
    }
}