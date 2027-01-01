//! Plugin optimizer eksternal (C ABI ala AmiBroker) dan engine proses eksternal
//! JSON-lines (opsional, dengan timeout & batas evaluasi).

use crate::OptimizeError;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

#[repr(C)]
pub struct PluginRequest {
    pub n_params: i32,
    pub min: *const f64,
    pub max: *const f64,
    pub step: *const f64,
    pub runs: i32,
    pub max_eval: i32,
    pub seed: u64,
    pub eval: Option<extern "C" fn(*mut c_void, *const f64, i32) -> f64>,
    pub ctx: *mut c_void,
    pub best_out: *mut f64,
}

extern "C" fn eval_trampoline<F>(ctx: *mut c_void, params: *const f64, n: i32) -> f64
where
    F: FnMut(&[f64]) -> f64,
{
    if ctx.is_null() || params.is_null() || n <= 0 {
        return f64::NEG_INFINITY;
    }
    let f = unsafe { &mut *(ctx as *mut F) };
    let slice = unsafe { std::slice::from_raw_parts(params, n as usize) };
    let v = f(slice);
    if v.is_finite() {
        v
    } else {
        f64::NEG_INFINITY
    }
}

fn lib_ext() -> &'static str {
    if cfg!(target_os = "windows") {
        "dll"
    } else if cfg!(target_os = "macos") {
        "dylib"
    } else {
        "so"
    }
}

fn candidate_names(name: &str) -> Vec<String> {
    let ext = lib_ext();
    if cfg!(target_os = "windows") {
        vec![name.to_string(), format!("{name}.dll"), format!("optimizer_{name}.dll")]
    } else {
        vec![
            name.to_string(),
            format!("lib{name}.{ext}"),
            format!("{name}.{ext}"),
            format!("liboptimizer_{name}.{ext}"),
        ]
    }
}

/// Cari file plugin di `AMIRUST_OPTIMIZER_PATH` (file atau direktori),
/// `data/optimizers/` (relatif cwd), dan `$AMIRUST_DATA_DIR/optimizers`.
pub fn find_plugin(name: &str) -> Result<PathBuf, OptimizeError> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(p) = std::env::var("AMIRUST_OPTIMIZER_PATH") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Ok(pb);
        }
        dirs.push(pb);
    }
    dirs.push(PathBuf::from("data/optimizers"));
    if let Ok(d) = std::env::var("AMIRUST_DATA_DIR") {
        dirs.push(PathBuf::from(d).join("optimizers"));
    }
    // Jika nama berupa path langsung yang ada.
    let direct = PathBuf::from(name);
    if direct.is_file() {
        return Ok(direct);
    }
    for dir in dirs {
        for cand in candidate_names(name) {
            let p = dir.join(&cand);
            if p.is_file() {
                return Ok(p);
            }
        }
    }
    Err(OptimizeError::Plugin(format!(
        "plugin optimizer '{name}' tidak ditemukan (dicari di data/optimizers, AMIRUST_OPTIMIZER_PATH, AMIRUST_DATA_DIR/optimizers)"
    )))
}

/// Jalankan plugin C ABI in-process (plugin adalah kode dipercaya).
pub fn run_plugin_file<F>(
    path: &Path,
    options: &[(String, f64)],
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: &mut F,
) -> Result<Vec<f64>, OptimizeError>
where
    F: FnMut(&[f64]) -> f64,
{
    unsafe {
        let lib = libloading::Library::new(path).map_err(|e| {
            OptimizeError::Plugin(format!("gagal memuat plugin {}: {e}", path.display()))
        })?;
        let init: libloading::Symbol<unsafe extern "C" fn() -> i32> = lib
            .get(b"OptimizerInit")
            .map_err(|e| OptimizeError::Plugin(format!("simbol OptimizerInit hilang: {e}")))?;
        let set_opt: libloading::Symbol<
            unsafe extern "C" fn(*const c_char, f64) -> i32,
        > = lib
            .get(b"OptimizerSetOption")
            .map_err(|e| OptimizeError::Plugin(format!("simbol OptimizerSetOption hilang: {e}")))?;
        let run: libloading::Symbol<unsafe extern "C" fn(*const PluginRequest) -> i32> = lib
            .get(b"OptimizerRun")
            .map_err(|e| OptimizeError::Plugin(format!("simbol OptimizerRun hilang: {e}")))?;
        let fin: libloading::Symbol<unsafe extern "C" fn() -> i32> = lib
            .get(b"OptimizerFinalize")
            .map_err(|e| OptimizeError::Plugin(format!("simbol OptimizerFinalize hilang: {e}")))?;
        let rc = init();
        if rc != 0 {
            return Err(OptimizeError::Plugin(format!("OptimizerInit gagal (kode {rc})")));
        }
        for (k, v) in options {
            let ck = CString::new(k.as_str()).map_err(|_| {
                OptimizeError::Plugin(format!("nama opsi plugin mengandung NUL: {k}"))
            })?;
            let rc = set_opt(ck.as_ptr(), *v);
            if rc != 0 {
                return Err(OptimizeError::Plugin(format!(
                    "OptimizerSetOption(\"{k}\") ditolak plugin (kode {rc})"
                )));
            }
        }
        let mut best = vec![f64::NAN; min.len()];
        let ctx: *mut F = eval;
        let req = PluginRequest {
            n_params: min.len() as i32,
            min: min.as_ptr(),
            max: max.as_ptr(),
            step: step.as_ptr(),
            runs: runs as i32,
            max_eval: max_eval as i32,
            seed,
            eval: Some(eval_trampoline::<F>),
            ctx: ctx as *mut c_void,
            best_out: best.as_mut_ptr(),
        };
        let rc = run(&req);
        let rc_fin = fin();
        if rc != 0 {
            return Err(OptimizeError::Plugin(format!("OptimizerRun gagal (kode {rc})")));
        }
        if rc_fin != 0 {
            return Err(OptimizeError::Plugin(format!(
                "OptimizerFinalize gagal (kode {rc_fin})"
            )));
        }
        if best.iter().any(|x| !x.is_finite()) {
            best = min.to_vec();
        }
        Ok(best)
    }
}

/// Jalankan proses eksternal dengan protokol JSON-lines:
/// host menulis `{"type":"init","params":[{name,min,max,step}],"runs":N,"max_eval":N,"seed":N}`;
/// proses membalas `{"type":"eval","params":[...]}` (host membalas `{"score":x}`),
/// atau `{"type":"done","best":[...]}`. Timeout & max eval ditegakkan host.
pub fn run_jsonl_process<F>(
    command: &str,
    options: &[(String, f64)],
    names: &[String],
    min: &[f64],
    max: &[f64],
    step: &[f64],
    runs: usize,
    max_eval: usize,
    seed: u64,
    eval: &mut F,
) -> Result<Vec<f64>, OptimizeError>
where
    F: FnMut(&[f64]) -> f64,
{
    use std::io::{BufRead, BufReader, Write};
    let parts: Vec<&str> = command.split_whitespace().collect();
    if parts.is_empty() {
        return Err(OptimizeError::Plugin("perintah engine jsonl kosong".into()));
    }
    let mut child = Command::new(parts[0])
        .args(&parts[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| OptimizeError::Plugin(format!("gagal menjalankan '{command}': {e}")))?;
    let mut stdin = child.stdin.take().ok_or_else(|| OptimizeError::Plugin("stdin tidak tersedia".into()))?;
    let stdout = child.stdout.take().ok_or_else(|| OptimizeError::Plugin("stdout tidak tersedia".into()))?;
    let (tx, rx) = mpsc::channel::<std::io::Result<String>>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines() {
            match line {
                Ok(l) => {
                    if tx.send(Ok(l)).is_err() {
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let timeout_ms = options
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("TimeoutMs"))
        .map(|(_, v)| v.max(1.0) as u64)
        .unwrap_or(5000);
    let timeout = Duration::from_millis(timeout_ms);
    let write_line = |stdin: &mut std::process::ChildStdin, s: &str| -> Result<(), OptimizeError> {
        writeln!(stdin, "{s}")
            .and_then(|_| stdin.flush())
            .map_err(|e| OptimizeError::Plugin(format!("gagal menulis ke proses optimizer: {e}")))
    };
    let params_json: Vec<serde_json::Value> = (0..names.len())
        .map(|i| {
            serde_json::json!({
                "name": names[i],
                "min": min[i],
                "max": max[i],
                "step": step[i]
            })
        })
        .collect();
    let mut init = serde_json::json!({
        "type": "init",
        "params": params_json,
        "runs": runs,
        "max_eval": max_eval,
        "seed": seed,
    });
    if let Some(obj) = init.as_object_mut() {
        let mut opts = serde_json::Map::new();
        for (k, v) in options {
            opts.insert(k.clone(), serde_json::json!(v));
        }
        obj.insert("options".into(), serde_json::Value::Object(opts));
    }
    write_line(&mut stdin, &init.to_string())?;
    let mut evals = 0usize;
    loop {
        let msg = match rx.recv_timeout(timeout) {
            Ok(Ok(l)) => l,
            Ok(Err(e)) => {
                let _ = child.kill();
                return Err(OptimizeError::Plugin(format!("gagal membaca stdout optimizer: {e}")));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(OptimizeError::Plugin(format!(
                    "engine jsonl timeout setelah {timeout_ms} ms"
                )));
            }
        };
        let trimmed = msg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
            let _ = child.kill();
            OptimizeError::Plugin(format!("JSON-lines tidak valid dari optimizer: {e}"))
        })?;
        match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "eval" => {
                if evals >= max_eval {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(OptimizeError::Plugin(format!(
                        "engine jsonl melampaui batas MaxEval ({max_eval})"
                    )));
                }
                let xs: Vec<f64> = v
                    .get("params")
                    .and_then(|p| p.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                if xs.len() != min.len() {
                    let _ = child.kill();
                    return Err(OptimizeError::Plugin(format!(
                        "engine jsonl mengirim {} parameter, diharapkan {}",
                        xs.len(),
                        min.len()
                    )));
                }
                let sc = eval(&xs);
                evals += 1;
                let reply = if sc.is_finite() {
                    serde_json::json!({"score": sc})
                } else {
                    serde_json::json!({"score": null})
                };
                write_line(&mut stdin, &reply.to_string())?;
            }
            "done" => {
                let best: Vec<f64> = v
                    .get("best")
                    .and_then(|b| b.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
                    .unwrap_or_default();
                let _ = child.wait();
                if best.len() != min.len() {
                    return Err(OptimizeError::Plugin(format!(
                        "engine jsonl mengirim best dengan {} parameter, diharapkan {}",
                        best.len(),
                        min.len()
                    )));
                }
                return Ok(best);
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(OptimizeError::Plugin(format!(
                    "pesan jsonl tidak dikenal dari optimizer: '{other}'"
                )));
            }
        }
    }
}

/// Parse nama engine jsonl: `jsonl:<perintah>` atau `jsonl` (pakai env AMIRUST_OPTIMIZER_PROCESS).
pub fn jsonl_command(engine: &str) -> Option<String> {
    if engine.eq_ignore_ascii_case("jsonl") {
        std::env::var("AMIRUST_OPTIMIZER_PROCESS").ok().filter(|s| !s.trim().is_empty())
    } else if let Some(rest) = engine.strip_prefix("jsonl:") {
        Some(rest.trim().to_string())
    } else {
        None
    }
}

#[allow(dead_code)]
fn _unused_cstr() {
    let _ = CStr::from_bytes_with_nul(b"\0");
}
