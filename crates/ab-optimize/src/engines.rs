//! Engine optimizer bawaan ala AmiBroker: `spso`, `trib`, `cmae`.
//! Semua deterministik dengan seed, memetakan kandidat kontinu ke grid parameter
//! (`step > 0`) dan dibatasi keras oleh `Runs`/`MaxEval`.

use crate::OptimizeError;

/// RNG deterministik (xorshift64*), tidak bergantung pada crate eksternal.
pub(crate) struct DetRng {
    state: u64,
}

impl DetRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x9e3779b97f4a7c15 } else { seed },
        }
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.uniform()
    }
}

/// Snap satu nilai ke grid `start + k*step` dalam `[start,end]`.
pub fn snap_value(x: f64, start: f64, end: f64, step: f64) -> f64 {
    let lo = start.min(end);
    let hi = start.max(end);
    if !x.is_finite() {
        return lo;
    }
    let clamped = x.clamp(lo, hi);
    if step <= 0.0 {
        return clamped;
    }
    let k = ((clamped - lo) / step).round();
    let v = lo + k * step;
    let v = v.clamp(lo, hi);
    (v * 1e9).round() / 1e9
}

pub fn snap_vec(x: &[f64], min: &[f64], max: &[f64], step: &[f64]) -> Vec<f64> {
    (0..x.len())
        .map(|i| snap_value(x[i], min[i], max[i], step.get(i).copied().unwrap_or(0.0)))
        .collect()
}

type EvalFn<'a> = &'a mut dyn FnMut(&[f64]) -> f64;

#[cfg(test)]
fn grid_count(min: &[f64], max: &[f64], step: &[f64]) -> usize {
    let mut n: usize = 1;
    for i in 0..min.len() {
        let s = step.get(i).copied().unwrap_or(0.0);
        if s > 0.0 {
            let c = ((max[i] - min[i]) / s + 1e-9).floor() as usize + 1;
            n = n.saturating_mul(c);
        }
    }
    n
}

/// Jalankan engine bawaan. Mengembalikan parameter terbaik (raw snapped).
pub fn run_builtin(
    name: &str,
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: EvalFn,
) -> Result<Vec<f64>, OptimizeError> {
    if min.is_empty() {
        return Err(OptimizeError::InvalidRange("minimal satu parameter".into()));
    }
    if min.len() != max.len() || min.len() != step.len() {
        return Err(OptimizeError::InvalidRange("panjang batas parameter tidak sama".into()));
    }
    match name {
        "spso" => Ok(spso(min, max, step, runs.max(1), max_eval.max(1), seed, eval)),
        "trib" => Ok(trib(min, max, step, runs.max(1), max_eval.max(1), seed, eval)),
        "cmae" => Ok(cmae(min, max, step, runs.max(1), max_eval.max(1), seed, eval)),
        other => Err(OptimizeError::InvalidConfig(format!(
            "engine optimizer tidak dikenal: '{other}'"
        ))),
    }
}

fn clamp_to_bounds(v: &mut [f64], min: &[f64], max: &[f64]) {
    for i in 0..v.len() {
        if !v[i].is_finite() {
            v[i] = min[i];
        }
        v[i] = v[i].clamp(min[i], max[i]);
    }
}

fn snap(v: &[f64], min: &[f64], max: &[f64], step: &[f64]) -> Vec<f64> {
    snap_vec(v, min, max, step)
}

/// SPSO 2007 (Standard Particle Swarm Optimization).
fn spso(
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: EvalFn,
) -> Vec<f64> {
    let d = min.len();
    let mut rng = DetRng::new(seed ^ 0x5350534f);
    let mut global_best = vec![0.0; d];
    let mut global_score = f64::NEG_INFINITY;
    let swarm = 20usize.min((max_eval).max(1));
    for run in 0..runs {
        let mut evals = 0usize;
        let mut pos: Vec<Vec<f64>> = Vec::with_capacity(swarm);
        let mut vel: Vec<Vec<f64>> = Vec::with_capacity(swarm);
        let mut pbest = vec![0.0; swarm];
        let mut pbest_pos: Vec<Vec<f64>> = Vec::with_capacity(swarm);
        let mut lbest = vec![f64::NEG_INFINITY; swarm];
        let mut lbest_pos: Vec<Vec<f64>> = Vec::with_capacity(swarm);
        let mut gbest_pos = vec![0.0; d];
        let mut gbest_score = f64::NEG_INFINITY;
        for i in 0..swarm {
            if evals >= max_eval {
                break;
            }
            let mut p: Vec<f64> = (0..d).map(|k| rng.range(min[k], max[k])).collect();
            let v: Vec<f64> = (0..d)
                .map(|k| rng.range(-(max[k] - min[k]).abs(), (max[k] - min[k]).abs()).abs() * 0.1)
                .collect();
            let s = snap(&p, min, max, step);
            p = s;
            let sc = eval(&p);
            evals += 1;
            if sc > gbest_score {
                gbest_score = sc;
                gbest_pos = p.clone();
            }
            if sc > pbest[i] {
                pbest[i] = sc;
                pbest_pos.push(p.clone());
            } else {
                pbest_pos.push(p.clone());
            }
            if sc > lbest[i] {
                lbest[i] = sc;
                lbest_pos.push(p.clone());
            } else {
                lbest_pos.push(p.clone());
            }
            pos.push(p);
            vel.push(v);
        }
        if pos.is_empty() {
            continue;
        }
        let inertia = 0.721;
        let c1 = 1.193;
        let c2 = 1.193;
        let mut stagnation = 0usize;
        while evals < max_eval {
            let mut improved = false;
            for i in 0..pos.len() {
                if evals >= max_eval {
                    break;
                }
                let ring = (i + 1) % pos.len();
                if pbest[ring] > pbest[i] {
                    // ring topology best of self + next
                }
                let neighbor_score = pbest[i];
                let neighbor_pos = &pbest_pos[i];
                // update velocity toward personal & global/neighbor best
                for k in 0..d {
                    let r1 = rng.uniform();
                    let r2 = rng.uniform();
                    let diff = max[k] - min[k];
                    vel[i][k] = inertia * vel[i][k]
                        + c1 * r1 * (neighbor_pos[k] - pos[i][k])
                        + c2 * r2 * (gbest_pos[k] - pos[i][k]);
                    vel[i][k] = vel[i][k].clamp(-diff.abs() * 0.5, diff.abs() * 0.5);
                    pos[i][k] = (pos[i][k] + vel[i][k]).clamp(min[k], max[k]);
                }
                let p = snap(&pos[i], min, max, step);
                pos[i] = p.clone();
                let sc = eval(&p);
                evals += 1;
                if sc > pbest[i] {
                    pbest[i] = sc;
                    pbest_pos[i] = p.clone();
                    improved = true;
                }
                if sc > lbest[i] {
                    lbest[i] = sc;
                    lbest_pos[i] = p.clone();
                }
                let _ = neighbor_score;
                if sc > gbest_score {
                    gbest_score = sc;
                    gbest_pos = p;
                    improved = true;
                }
            }
            if improved {
                stagnation = 0;
            } else {
                stagnation += 1;
                if stagnation >= 10 {
                    // reinitialisasi sebagian partikel
                    let worst = pos.len() / 2 + 1;
                    for _ in 0..worst.min(pos.len()) {
                        if evals >= max_eval {
                            break;
                        }
                        let mut p: Vec<f64> = (0..d).map(|k| rng.range(min[k], max[k])).collect();
                        p = snap(&p, min, max, step);
                        let sc = eval(&p);
                        evals += 1;
                        if sc > gbest_score {
                            gbest_score = sc;
                            gbest_pos = p;
                        }
                    }
                    stagnation = 0;
                }
            }
        }
        if gbest_score > global_score {
            global_score = gbest_score;
            global_best = gbest_pos;
        }
        let _ = run;
    }
    if global_score == f64::NEG_INFINITY {
        global_best = snap(min, min, max, step);
    }
    global_best
}

/// Tribes-D: adaptive PSO tanpa parameter (ukuran population & indepensi adaptif).
fn trib(
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: EvalFn,
) -> Vec<f64> {
    let d = min.len();
    let mut rng = DetRng::new(seed ^ 0x54524942);
    let mut best = snap(min, min, max, step);
    let mut best_score = f64::NEG_INFINITY;
    for _ in 0..runs {
        let mut evals = 0usize;
        let mut pop: Vec<Vec<f64>> = Vec::new();
        let mut pop_score: Vec<f64> = Vec::new();
        let pop_size = 10usize.min(max_eval.max(1));
        for _ in 0..pop_size {
            if evals >= max_eval {
                break;
            }
            let mut p: Vec<f64> = (0..d).map(|k| rng.range(min[k], max[k])).collect();
            p = snap(&p, min, max, step);
            let sc = eval(&p);
            evals += 1;
            if sc > best_score {
                best_score = sc;
                best = p.clone();
            }
            pop.push(p);
            pop_score.push(sc);
        }
        let mut stagnation = 0usize;
        let mut radius: Vec<f64> = (0..d).map(|k| (max[k] - min[k]).abs() * 0.25).collect();
        while evals < max_eval {
            // pilih induk terbaik dari subset acak (tournament)
            let a = (rng.next_u64() as usize) % pop.len();
            let b = (rng.next_u64() as usize) % pop.len();
            let parent = if pop_score[a] >= pop_score[b] { &pop[a] } else { &pop[b] };
            let mut child = parent.clone();
            for k in 0..d {
                if rng.uniform() < 0.5 {
                    child[k] += rng.range(-radius[k], radius[k]);
                }
                child[k] = child[k].clamp(min[k], max[k]);
            }
            let child = snap(&child, min, max, step);
            let sc = eval(&child);
            evals += 1;
            if sc > pop_score[a.min(pop_score.len() - 1)] {
                let idx = (rng.next_u64() as usize) % pop.len();
                pop[idx] = child.clone();
                pop_score[idx] = sc;
                stagnation = 0;
            } else {
                stagnation += 1;
            }
            if sc > best_score {
                best_score = sc;
                best = child;
                stagnation = 0;
            }
            if stagnation >= 15 {
                radius = radius.iter().map(|r| (*r * 0.7).max(1e-9)).collect();
                stagnation = 0;
            }
        }
    }
    best
}

/// CMA-ES sederhana dengan restart (diagonal covariance / (mu, lambda)-ES adaptif).
fn cmae(
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: EvalFn,
) -> Vec<f64> {
    let d = min.len();
    let mut rng = DetRng::new(seed ^ 0x434d4145);
    let mut best = snap(min, min, max, step);
    let mut best_score = f64::NEG_INFINITY;
    let lambda = (4 + (3.0 * (d as f64).ln()).floor() as usize).max(4);
    let mu = (lambda / 2).max(1);
    for _ in 0..runs {
        let mut evals = 0usize;
        let mut mean: Vec<f64> = (0..d).map(|k| (min[k] + max[k]) * 0.5).collect();
        let mut sigma: Vec<f64> = (0..d).map(|k| (max[k] - min[k]).abs() * 0.3).collect();
        let mut weights: Vec<f64> = (0..mu)
            .map(|i| ((mu as f64 + 0.5).ln() - ((i + 1) as f64).ln()).max(1e-6))
            .collect();
        let wsum: f64 = weights.iter().sum();
        for w in &mut weights {
            *w /= wsum;
        }
        let mut stagnation = 0usize;
        while evals < max_eval {
            let mut pop: Vec<(Vec<f64>, f64)> = Vec::with_capacity(lambda);
            for _ in 0..lambda {
                if evals >= max_eval {
                    break;
                }
                let mut x: Vec<f64> = (0..d)
                    .map(|k| {
                        // Box-Muller
                        let u1 = rng.uniform().max(1e-12);
                        let u2 = rng.uniform();
                        let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
                        mean[k] + sigma[k] * z
                    })
                    .collect();
                clamp_to_bounds(&mut x, min, max);
                let p = snap(&x, min, max, step);
                let sc = eval(&p);
                evals += 1;
                if sc > best_score {
                    best_score = sc;
                    best = p.clone();
                }
                pop.push((p, sc));
            }
            if pop.is_empty() {
                break;
            }
            pop.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let mut new_mean = vec![0.0; d];
            for (i, (p, _)) in pop.iter().take(mu).enumerate() {
                let w = weights[i];
                for k in 0..d {
                    new_mean[k] += w * p[k];
                }
            }
            let shift: f64 = (0..d)
                .map(|k| (new_mean[k] - mean[k]).abs())
                .fold(0.0, f64::max);
            mean = new_mean;
            clamp_to_bounds(&mut mean, min, max);
            let improved = shift > 1e-12;
            if improved {
                stagnation = 0;
            } else {
                stagnation += 1;
                sigma = sigma.iter().map(|s| (*s * 0.85).max(1e-9)).collect();
            }
            if stagnation >= 20 {
                sigma = sigma.iter().map(|s| (*s * 0.5).max(1e-9)).collect();
                stagnation = 0;
            }
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quadratic(x: &[f64]) -> f64 {
        -(x.iter().map(|v| (v - 3.0) * (v - 3.0)).sum::<f64>()) + 10.0
    }

    #[test]
    fn spso_deterministic_and_finds_optimum() {
        let min = [0.0, 0.0];
        let max = [10.0, 10.0];
        let step = [0.0, 0.0];
        let mut calls1 = Vec::new();
        let best1 = run_builtin("spso", &min, &max, &step, 1, 500, 42, &mut |x| {
            calls1.push(x.to_vec());
            quadratic(x)
        })
        .unwrap();
        let mut calls2 = Vec::new();
        let best2 = run_builtin("spso", &min, &max, &step, 1, 500, 42, &mut |x| {
            calls2.push(x.to_vec());
            quadratic(x)
        })
        .unwrap();
        assert_eq!(calls1, calls2);
        assert!(calls1.len() <= 500);
        assert!((best1[0] - 3.0).abs() < 0.5, "x={:?}", best1);
        assert!((best1[1] - 3.0).abs() < 0.5, "x={:?}", best1);
        assert_eq!(best1, best2);
    }

    #[test]
    fn trib_and_cmae_find_optimum_within_budget() {
        let min = [0.0, 0.0];
        let max = [10.0, 10.0];
        let step = [0.0, 0.0];
        for name in ["trib", "cmae"] {
            let mut count = 0usize;
            let best = run_builtin(name, &min, &max, &step, 2, 300, 7, &mut |x| {
                count += 1;
                quadratic(x)
            })
            .unwrap();
            assert!(count <= 600, "{name} eval={count}");
            assert!((best[0] - 3.0).abs() < 0.5, "{name} x={:?}", best);
            assert!((best[1] - 3.0).abs() < 0.5, "{name} x={:?}", best);
        }
    }

    #[test]
    fn grid_mapping_clamps_and_snaps() {
        let x = snap_vec(&[-5.0, 4.3, 99.0], &[0.0, 0.0, 1.0], &[10.0, 5.0, 5.0], &[1.0, 1.0, 1.0]);
        assert_eq!(x, vec![0.0, 4.0, 5.0]);
        let x = snap_vec(&[2.7], &[0.0], &[10.0], &[5.0]);
        assert_eq!(x, vec![5.0]);
        assert!(grid_count(&[0.0], &[10.0], &[1.0]) == 11);
    }

    #[test]
    fn invalid_evaluations_do_not_stop_engine() {
        let mut seen = 0usize;
        let best = run_builtin("spso", &[0.0], &[4.0], &[1.0], 1, 40, 1, &mut |x| {
            seen += 1;
            if x[0] < 2.0 {
                f64::NEG_INFINITY
            } else {
                -(x[0] - 3.0).powi(2)
            }
        })
        .unwrap();
        assert!(seen > 0 && seen <= 40);
        assert_eq!(best, vec![3.0]);
    }
}
