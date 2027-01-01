//! CLI headless AmiRust: fetch/impor data IDX, jalankan backtest, optimasi,
//! walk-forward, Monte Carlo, dan ekspor laporan.

use ab_core::{time, BacktestConfig, BarSeries, CommissionModel, ExecutionTiming, Instrument, PortfolioConfig, SizingModel, SlippageModel, StrategySelection};
use ab_data::{default_data_dir, fetch_yahoo, parse_csv, Store, SymbolMeta};
use ab_engine::portfolio::run_backtest_portfolio;
use ab_engine::run_backtest_with_series;
use ab_optimize::{
    monte_carlo, walk_forward, MonteCarloConfig, MonteCarloMethod, Objective,
    ParamRange, WalkForwardConfig,
};
use ab_report::{equity_csv, orders_csv, report_html, report_json, report_pdf, trades_csv};
use ab_strategy::{
    generate_symbol_signals_with_run, generate_with_ctx, list_strategies,
    selection_needs_foreign, RunState,
};
use serde_json::json;
use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let store = Store::new(default_data_dir());
    let res = match args.first().map(|s| s.as_str()) {
        None | Some("help") | Some("--help") | Some("-h") => {
            print_help();
            Ok(())
        }
        Some("list") => cmd_list(&store),
        Some("fetch") => cmd_fetch(&store, &args[1..]),
        Some("import") => cmd_import(&store, &args[1..]),
        Some("delete") => {
            let Some(sym) = args.get(1) else {
                eprintln!("pemakaian: amirust delete <SYMBOL>");
                return ExitCode::FAILURE;
            };
            store.delete_series(sym).map(|_| println!("Dihapus: {}", Store::key(sym)))
        }
        Some("strategies") => {
            for s in list_strategies() {
                println!("- {} ({}) : {}", s.name, s.label, s.description);
            }
            Ok(())
        }
        Some("runs") => cmd_runs(&store),
        Some("show-run") => {
            let Some(id) = args.get(1) else {
                eprintln!("pemakaian: amirust show-run <ID>");
                return ExitCode::FAILURE;
            };
            store.load_run(id).map(|r| {
                println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
            })
        }
        Some("backtest") => cmd_backtest(&store, &args[1..]),
        Some("backtest-universe") => cmd_backtest_universe(&store, &args[1..]),
        Some("scan") => cmd_scan_explore(&store, &args[1..], false),
        Some("explore") => cmd_scan_explore(&store, &args[1..], true),
        Some("optimize") => cmd_optimize(&store, &args[1..]),
        Some("walkforward") => cmd_walkforward(&store, &args[1..]),
        Some("montecarlo") => cmd_montecarlo(&store, &args[1..]),
        Some("export") => cmd_export(&store, &args[1..]),
        Some(other) => {
            eprintln!("Perintah tidak dikenal: {other}");
            print_help();
            return ExitCode::FAILURE;
        }
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        r#"AmiRust CLI — backtest saham IDX (harian)

Pemakaian:
  amirust list
  amirust fetch <SYMBOL> [--raw]            # ambil dari Yahoo (.JK), default adjusted
  amirust import <SYMBOL> <FILE.csv> [--raw]
  amirust delete <SYMBOL>
  amirust strategies
  amirust backtest --symbol <SYMBOL> [opsi]
      --strategy sma_cross|ema_cross|rsi_reversion|donchian_breakout|macd_cross|buy_hold
      --params fast=10,slow=30
      --code "Buy = Cross(MA(C,10), MA(C,30)); Sell = ...;"   (atau --code-file <path>)
      --cash 100000000
      --buy-fee 0.15 --sell-fee 0.25 --fee-type percent|fixed|none
      --slippage 0.0                       # persen
      --sizing equity|capital|shares      # --size-value 100
      --execution next_open|next_close|same_close
      --start YYYY-MM-DD --end YYYY-MM-DD
      --benchmark IHSG                     # default IHSG bila ada di cache
      --no-close-at-end
      --save                               # simpan ke riwayat run
      --json                               # keluarkan hasil lengkap JSON

  amirust backtest-universe --symbols BBCA,BBRI,BMRI [--max-pos 2] [opsi backtest]
      atau --universe <file.csv> (satu simbol per baris / kolom pertama)
      --max-pos N --max-long N --max-short N --max-ranked N --separate-rank
      mode portofolio Regular; --save/--json/--strategy/--code-file/--params didukung

  amirust optimize --symbol <SYMBOL> --strategy <NAMA> --grid <nama>=<awal>:<akhir>:<step>,...
      [opsi backtest di atas] [--objective sharpe|cagr|total_return|sortino|calmar|profit_factor|expectancy]
      [--min-trades 5] [--max-combinations 2000] [--json]
      Formula AFL-like: --code-file f.afl (--grid opsional; rentang diambil dari Optimize())
        contoh: fast = Optimize("fast", 10, 5, 25, 5);

  amirust walkforward --symbol <SYMBOL> --strategy <NAMA> --grid <...>
      [--is-bars 750] [--oos-bars 250] [--step-bars 250] [--anchored]
      [--objective ...] [--min-trades 5] [--max-combinations 2000] [opsi backtest] [--json]
      (formula dengan Optimize() juga didukung: --code-file f.afl, --grid opsional)

  amirust montecarlo --run <RUN_ID> [--runs 1000] [--seed 42]
      [--method daily_returns|trade_bootstrap] [--horizon N] [--json]

  amirust scan --symbols A,B --code "...";  amirust explore --symbols A,B --code-file f.afl [--json]
      formula Explore: Filter, AddColumn(arr,"Nama",fmt), AddTextColumn("teks","Nama",fmt), SetSortColumns(...)

  amirust export <RUN_ID> [--format html|html_bundle|csv|equity_csv|orders_csv|pdf|json] [--out <FILE|DIR>]

  amirust runs
  amirust show-run <ID>
"#
    );
}

fn flag(args: &[String], name: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == name {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = args[i].strip_prefix(&format!("{name}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn parse_err(msg: impl Into<String>) -> ab_data::DataError {
    ab_data::DataError::Parse(msg.into())
}

fn parse_objective(args: &[String]) -> Result<Objective, ab_data::DataError> {
    match flag(args, "--objective") {
        None => Ok(Objective::Sharpe),
        Some(s) => Objective::parse(&s)
            .ok_or_else(|| parse_err(format!("objective tidak dikenal: {s}"))),
    }
}

/// Parse `--grid fast=5:30:5,slow=40:100:10` menjadi daftar rentang parameter.
/// Untuk formula `--grid` boleh dihilangkan: rentang diambil dari
/// `Optimize(nama, default, min, max, step)` di dalam formula.
fn parse_grid(args: &[String]) -> Result<Vec<ParamRange>, ab_data::DataError> {
    let Some(spec) = flag(args, "--grid") else {
        return Ok(Vec::new());
    };
    let mut ranges = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((name, vals)) = part.split_once('=') else {
            return Err(parse_err(format!("grid tidak valid: {part} (contoh fast=5:30:5)")));
        };
        let nums: Vec<&str> = vals.split(':').collect();
        if nums.len() < 2 || nums.len() > 3 {
            return Err(parse_err(format!("rentang grid tidak valid: {part}")));
        }
        let start: f64 = nums[0]
            .trim()
            .parse()
            .map_err(|_| parse_err(format!("angka awal tidak valid di {part}")))?;
        let end: f64 = nums[1]
            .trim()
            .parse()
            .map_err(|_| parse_err(format!("angka akhir tidak valid di {part}")))?;
        let step: f64 = if nums.len() == 3 {
            nums[2]
                .trim()
                .parse()
                .map_err(|_| parse_err(format!("step tidak valid di {part}")))?
        } else {
            1.0
        };
        ranges.push(ParamRange {
            name: name.trim().to_string(),
            start,
            end,
            step,
        });
    }
    if ranges.is_empty() {
        return Err(parse_err("--grid kosong"));
    }
    Ok(ranges)
}

fn parse_params_map(args: &[String]) -> std::collections::BTreeMap<String, f64> {
    let mut params = std::collections::BTreeMap::new();
    if let Some(ps) = flag(args, "--params") {
        for pair in ps.split(',') {
            if let Some((k, v)) = pair.split_once('=') {
                if let Ok(n) = v.trim().parse::<f64>() {
                    params.insert(k.trim().to_string(), n);
                }
            }
        }
    }
    params
}

fn parse_strategy(args: &[String]) -> Result<StrategySelection, ab_data::DataError> {
    if let Some(code) = flag(args, "--code") {
        Ok(StrategySelection::Formula { code, params: parse_params_map(args) })
    } else if let Some(path) = flag(args, "--code-file") {
        let code = fs::read_to_string(&path)
            .map_err(|e| parse_err(format!("baca {path}: {e}")))?;
        Ok(StrategySelection::Formula { code, params: parse_params_map(args) })
    } else {
        let name = flag(args, "--strategy").unwrap_or_else(|| "sma_cross".into());
        let mut params = serde_json::Map::new();
        for (k, n) in parse_params_map(args) {
            params.insert(k, json!(n));
        }
        Ok(StrategySelection::Builtin {
            name,
            params: serde_json::Value::Object(params),
        })
    }
}

fn parse_config(args: &[String]) -> (BacktestConfig, Option<i64>, Option<i64>) {
    let mut cfg = BacktestConfig::default();
    if let Some(c) = flag(args, "--cash").and_then(|s| s.parse::<f64>().ok()) {
        cfg.initial_cash = c;
    }
    let fee_type = flag(args, "--fee-type").unwrap_or_else(|| "percent".into());
    match fee_type.as_str() {
        "none" => cfg.commission = CommissionModel::None,
        "fixed" => {
            let per = flag(args, "--fee-fixed").and_then(|s| s.parse().ok()).unwrap_or(0.0);
            cfg.commission = CommissionModel::Fixed { per_trade: per };
        }
        _ => {
            cfg.commission = CommissionModel::Percent {
                buy_pct: flag(args, "--buy-fee").and_then(|s| s.parse().ok()).unwrap_or(0.15),
                sell_pct: flag(args, "--sell-fee").and_then(|s| s.parse().ok()).unwrap_or(0.25),
                min_fee: flag(args, "--min-fee").and_then(|s| s.parse().ok()).unwrap_or(0.0),
            };
        }
    }
    if let Some(sl) = flag(args, "--slippage").and_then(|s| s.parse::<f64>().ok()) {
        cfg.slippage = if sl <= 0.0 {
            SlippageModel::None
        } else {
            SlippageModel::Percent { pct: sl }
        };
    }
    let sizing_kind = flag(args, "--sizing").unwrap_or_else(|| "equity".into());
    let size_value = flag(args, "--size-value").and_then(|s| s.parse::<f64>().ok()).unwrap_or(100.0);
    cfg.sizing = match sizing_kind.as_str() {
        "shares" => SizingModel::FixedShares { shares: size_value },
        "capital" => SizingModel::FixedCapital { amount: size_value },
        _ => SizingModel::PercentEquity { pct: size_value },
    };
    if let Some(ex) = flag(args, "--execution") {
        cfg.execution = match ex.as_str() {
            "next_close" => ExecutionTiming::NextClose,
            "same_close" => ExecutionTiming::SameClose,
            _ => ExecutionTiming::NextOpen,
        };
    }
    if has_flag(args, "--no-close-at-end") {
        cfg.close_at_end = false;
    }
    if let Some(rf) = flag(args, "--risk-free").and_then(|s| s.parse::<f64>().ok()) {
        cfg.risk_free_rate = rf;
    }
    cfg.benchmark = match flag(args, "--benchmark") {
        Some(b) if b.eq_ignore_ascii_case("none") => None,
        Some(b) => Some(Store::key(&b)),
        None => Some("IHSG".into()),
    };
    let start = flag(args, "--start").and_then(|s| time::parse_date_ms(&s));
    let end = flag(args, "--end").and_then(|s| time::parse_date_ms(&s));
    cfg.start = start;
    cfg.end = end;
    (cfg, start, end)
}

struct LoadedInputs {
    inst: Instrument,
    series: BarSeries,
    meta: SymbolMeta,
    cfg: BacktestConfig,
    benchmark: Option<BarSeries>,
    strategy: StrategySelection,
}

fn load_inputs(store: &Store, args: &[String]) -> ab_data::DataResult<LoadedInputs> {
    let symbol = flag(args, "--symbol").unwrap_or_else(|| "BBCA".into());
    let (inst, series, meta) = store.load_series(&symbol)?;
    let strategy = parse_strategy(args)?;
    let (cfg, start, end) = parse_config(args);
    let filtered = series.filter_range(start, end);
    if filtered.bars.is_empty() {
        return Err(parse_err("rentang tanggal tidak berisi data"));
    }
    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    Ok(LoadedInputs {
        inst,
        series: filtered,
        meta,
        cfg,
        benchmark,
        strategy,
    })
}

fn cmd_list(store: &Store) -> ab_data::DataResult<()> {
    let list = store.list_series()?;
    if list.is_empty() {
        println!("Belum ada data di {}", store.dir.display());
        return Ok(());
    }
    println!("{:<8} {:>6}  {:<12} {:<12} {:<8} {}", "SIMBOL", "BAR", "MULAI", "AKHIR", "ADJ", "SUMBER");
    for s in list {
        println!(
            "{:<8} {:>6}  {:<12} {:<12} {:<8} {}",
            s.symbol,
            s.bars,
            time::format_date(s.start_ts),
            time::format_date(s.end_ts),
            if s.adjusted { "ya" } else { "tidak" },
            s.source
        );
    }
    Ok(())
}

fn cmd_fetch(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let Some(symbol) = args.first() else {
        return Err(parse_err("pemakaian: amirust fetch <SYMBOL> [--raw]"));
    };
    let adjusted = !has_flag(args, "--raw");
    let (inst, series, source) = fetch_yahoo(symbol, None, None, adjusted)?;
    let meta = store.save_series(&inst, &series, &source, time::now_ms())?;
    println!(
        "Tersimpan: {} — {} bar ({} s.d. {}), adjusted={}, sumber={}",
        meta.instrument.symbol,
        meta.bars,
        time::format_date(meta.start_ts),
        time::format_date(meta.end_ts),
        meta.adjusted,
        meta.source
    );
    Ok(())
}

fn cmd_import(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    if args.len() < 2 {
        return Err(parse_err("pemakaian: amirust import <SYMBOL> <FILE.csv> [--raw]"));
    }
    let symbol = &args[0];
    let path = &args[1];
    let adjusted = !has_flag(args, "--raw");
    let text = fs::read_to_string(path)?;
    let parsed = parse_csv(&text, symbol, adjusted)?;
    for w in &parsed.warnings {
        eprintln!("peringatan: {w}");
    }
    let inst = Instrument::idx(Store::key(symbol));
    let meta = store.save_series(&inst, &parsed.series, "csv", time::now_ms())?;
    println!(
        "Tersimpan: {} — {} bar ({} s.d. {}), dilewati={}",
        meta.instrument.symbol,
        meta.bars,
        time::format_date(meta.start_ts),
        time::format_date(meta.end_ts),
        parsed.skipped
    );
    Ok(())
}

fn cmd_runs(store: &Store) -> ab_data::DataResult<()> {
    let runs = store.list_runs()?;
    if runs.is_empty() {
        println!("Belum ada run tersimpan.");
        return Ok(());
    }
    for r in runs {
        println!(
            "{}  {}  {}  total={:.2}%  CAGR={:.2}%  maxDD={:.2}%  trades={}",
            &r.id[..r.id.len().min(12)],
            r.symbol,
            r.strategy,
            r.total_return * 100.0,
            r.cagr * 100.0,
            r.max_drawdown * 100.0,
            r.trades
        );
    }
    Ok(())
}

fn cmd_backtest(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let symbol = flag(args, "--symbol").unwrap_or_else(|| "BBCA".into());
    let (inst, series, meta) = store.load_series(&symbol)?;
    let strategy = parse_strategy(args)?;
    let (cfg, start, end) = parse_config(args);
    let series = series.filter_range(start, end);
    if series.bars.is_empty() {
        return Err(parse_err("rentang tanggal tidak berisi data"));
    }

    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    let extras = if selection_needs_foreign(&strategy) {
        store.load_all_series().unwrap_or_default()
    } else {
        Vec::new()
    };
    let result = run_backtest_with_series(
        &meta.instrument.symbol,
        &inst,
        &series.bars,
        &strategy,
        &cfg,
        Some(meta.source.clone()),
        meta.adjusted,
        benchmark.as_ref(),
        &extras,
    )
    .map_err(|e| parse_err(e.to_string()))?;

    if has_flag(args, "--save") {
        store.save_run(&result)?;
    }
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&result).unwrap_or_default());
        return Ok(());
    }
    let m = &result.metrics;
    println!(
        "Run {} — {} ({}, {})",
        &result.manifest.id[..12],
        symbol,
        time::format_date(result.manifest.start_ts),
        time::format_date(result.manifest.end_ts)
    );
    println!("Modal awal   : Rp {:.0}", m.initial_equity);
    println!("Ekuitas akhir: Rp {:.0}", m.final_equity);
    println!("Total return : {:.2}%   CAGR: {:.2}%", m.total_return * 100.0, m.cagr * 100.0);
    println!("Max drawdown : {:.2}% ({} bar)", m.max_drawdown * 100.0, m.max_drawdown_duration_bars);
    println!(
        "Sharpe       : {}   Sortino: {}   Calmar: {}",
        m.sharpe.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        m.sortino.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        m.calmar.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into())
    );
    println!("Volatilitas  : {:.2}%", m.volatility * 100.0);
    println!(
        "Trade        : {}   Win rate: {:.2}%   Profit factor: {}   Expectancy: Rp {:.0}",
        m.trades,
        m.win_rate * 100.0,
        m.profit_factor.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        m.expectancy
    );
    println!(
        "Komisi total : Rp {:.0}   Slippage: Rp {:.0}   Exposure: {:.1}%   Turnover: {:.2}x",
        m.total_commission,
        m.total_slippage,
        m.exposure * 100.0,
        m.turnover
    );
    if let Some(br) = m.benchmark_return {
        println!(
            "Benchmark    : {:.2}%   Alpha: {}   Beta: {}   Corr: {}",
            br * 100.0,
            m.alpha.map(|x| format!("{:.2}", x * 100.0)).unwrap_or_else(|| "—".into()),
            m.beta.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
            m.correlation.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into())
        );
    }
    println!(
        "Manifest     : bars_hash={}…  adjusted={}",
        &result.manifest.bars_hash[..12],
        result.manifest.adjusted
    );
    Ok(())
}

fn parse_universe(args: &[String]) -> Result<Vec<String>, ab_data::DataError> {
    let mut raw: Vec<String> = Vec::new();
    if let Some(list) = flag(args, "--symbols") {
        raw = list.split(',').map(|s| s.trim().to_string()).collect();
    } else if let Some(path) = flag(args, "--universe") {
        let text = fs::read_to_string(&path)
            .map_err(|e| parse_err(format!("baca {path}: {e}")))?;
        for (i, line) in text.lines().enumerate() {
            let first = line.split([',', ';', '\t']).next().unwrap_or("").trim();
            if first.is_empty() {
                continue;
            }
            let lower = first.to_ascii_lowercase();
            if i == 0 && (lower == "symbol" || lower == "simbol" || lower == "kode" || lower == "ticker") {
                continue;
            }
            raw.push(first.to_string());
        }
    } else {
        return Err(parse_err("pemakaian: backtest-universe --symbols A,B,C atau --universe file.csv"));
    }
    let mut out: Vec<String> = Vec::new();
    for s in raw {
        let k = Store::key(&s);
        if !k.is_empty() && !out.contains(&k) {
            out.push(k);
        }
    }
    Ok(out)
}

fn cmd_backtest_universe(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let symbols = parse_universe(args)?;
    if symbols.len() < 2 {
        return Err(parse_err("backtest-universe butuh minimal 2 simbol"));
    }
    let strategy = parse_strategy(args)?;
    let (mut cfg, start, end) = parse_config(args);
    let mut portfolio = PortfolioConfig::default();
    if let Some(n) = flag(args, "--max-pos").and_then(|s| s.parse::<usize>().ok()) {
        portfolio.max_open_positions = n;
    }
    if let Some(n) = flag(args, "--max-long").and_then(|s| s.parse::<usize>().ok()) {
        portfolio.max_open_long = Some(n);
    }
    if let Some(n) = flag(args, "--max-short").and_then(|s| s.parse::<usize>().ok()) {
        portfolio.max_open_short = Some(n);
    }
    if let Some(n) = flag(args, "--max-ranked").and_then(|s| s.parse::<usize>().ok()) {
        portfolio.max_ranked = Some(n);
    }
    portfolio.separate_long_short_rank = has_flag(args, "--separate-rank");
    cfg.portfolio = Some(portfolio);

    let mut valid: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    let mut series_list: Vec<BarSeries> = Vec::new();
    let mut first_inst: Option<Instrument> = None;
    let mut data_source: Option<String> = None;
    let mut all_adjusted = true;
    let mut any_meta = false;
    for sym in &symbols {
        match store.load_series(sym) {
            Ok((inst, series, meta)) => {
                let filtered = series.filter_range(start, end);
                if filtered.bars.is_empty() {
                    skipped.push(sym.clone());
                    continue;
                }
                if first_inst.is_none() {
                    first_inst = Some(inst);
                    data_source = Some(meta.source.clone());
                }
                all_adjusted = all_adjusted && meta.adjusted;
                any_meta = true;
                valid.push(sym.clone());
                series_list.push(filtered);
            }
            Err(_) => skipped.push(sym.clone()),
        }
    }
    if valid.len() < 2 {
        return Err(parse_err("kurang dari 2 simbol yang punya data pada periode ini"));
    }
    let instrument = first_inst.unwrap();
    let mut run_state = RunState::default();
    let mut all_series = series_list.clone();
    if selection_needs_foreign(&strategy) {
        for s in store.load_all_series().unwrap_or_default() {
            if !all_series.iter().any(|x| x.symbol.eq_ignore_ascii_case(&s.symbol)) {
                all_series.push(s);
            }
        }
    }
    let candidates = generate_symbol_signals_with_run(&valid, &strategy, &all_series, &mut run_state)
        .map_err(|e| parse_err(e.to_string()))?;
    let benchmark = cfg
        .benchmark
        .as_ref()
        .and_then(|b| store.load_series(b).ok())
        .map(|(_, s, _)| s);
    let mut result = run_backtest_portfolio(
        candidates,
        &series_list,
        &instrument,
        &strategy,
        &cfg,
        data_source,
        any_meta && all_adjusted,
        benchmark.as_ref(),
    )
    .map_err(|e| parse_err(e.to_string()))?;
    result.manifest.warnings = run_state.warnings.clone();
    if has_flag(args, "--save") {
        store.save_run(&result)?;
    }
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&result).unwrap_or_default());
        return Ok(());
    }
    let m = &result.metrics;
    println!(
        "Run {} — portofolio [{}] ({}, {})",
        &result.manifest.id[..12],
        valid.join(", "),
        time::format_date(result.manifest.start_ts),
        time::format_date(result.manifest.end_ts)
    );
    if !skipped.is_empty() {
        println!("Dilewati     : {}", skipped.join(", "));
    }
    println!("Modal awal   : Rp {:.0}", m.initial_equity);
    println!("Ekuitas akhir: Rp {:.0}", m.final_equity);
    println!("Total return : {:.2}%   CAGR: {:.2}%", m.total_return * 100.0, m.cagr * 100.0);
    println!("Max drawdown : {:.2}%", m.max_drawdown * 100.0);
    println!("Trade        : {}   Win rate: {:.2}%", m.trades, m.win_rate * 100.0);
    for sym in &valid {
        let ts: Vec<_> = result
            .trades
            .iter()
            .filter(|t| t.symbol.as_deref() == Some(sym.as_str()))
            .collect();
        let pnl: f64 = ts.iter().map(|t| t.pnl).sum();
        println!("  {:<8} {:>4} trade   PnL Rp {:>14.0}", sym, ts.len(), pnl);
    }
    Ok(())
}

fn cmd_optimize(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let input = load_inputs(store, args)?;
    let ranges = parse_grid(args)?;
    let objective = parse_objective(args)?;
    let min_trades = flag(args, "--min-trades")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let max_combinations = flag(args, "--max-combinations")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(2000);
    let smart = has_flag(args, "--smart")
        || flag(args, "--smart").map(|v| v == "true" || v == "1").unwrap_or(false);
    let seed = flag(args, "--seed")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(42);
    let extras = if selection_needs_foreign(&input.strategy) {
        store.load_all_series().unwrap_or_default()
    } else {
        Vec::new()
    };
    let res = ab_optimize::grid_search_opts_series(
        &input.meta.instrument.symbol,
        &input.inst,
        &input.series.bars,
        input.benchmark.as_ref(),
        Some(input.meta.source.clone()),
        input.meta.adjusted,
        &input.strategy,
        &input.cfg,
        &ranges,
        objective,
        min_trades,
        max_combinations,
        smart,
        seed,
        &extras,
    )
    .map_err(|e| parse_err(e.to_string()))?;

    if let Some(path) = flag(args, "--out-csv") {
        fs::write(&path, ab_optimize::grid_to_csv(&res))?;
        println!("CSV optimasi tersimpan: {path} ({} baris)", res.cells.len());
    }
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
        return Ok(());
    }
    println!(
        "Optimasi {} — {} ({} s.d. {}) · {} kombinasi, {} dievaluasi, {} dilewati · {} ms",
        input.meta.instrument.symbol,
        res.strategy,
        time::format_date(res.start_ts),
        time::format_date(res.end_ts),
        res.total_combinations,
        res.evaluated,
        res.skipped,
        res.elapsed_ms
    );
    println!(
        "Objektif: {} ({}), min trade: {}",
        res.objective.label(),
        serde_json::to_string(&res.objective).unwrap_or_default(),
        res.min_trades
    );
    match &res.best {
        Some(b) => println!(
            "Terbaik: {}  →  {} = {}",
            ab_optimize::format_params(&b.params),
            res.objective.label(),
            b.score.map(|x| format!("{x:.4}")).unwrap_or_else(|| "—".into())
        ),
        None => println!("Tidak ada kombinasi yang memenuhi syarat min_trades."),
    }
    println!();
    println!(
        "{:>3}  {:<28} {:>10} {:>10} {:>10} {:>8} {:>8} {:>8} {:>6}",
        "#", "PARAMETER", "SKOR", "RETURN%", "CAGR%", "MAXDD%", "TRADE", "WIN%", "PF"
    );
    for (i, c) in res.cells.iter().take(20).enumerate() {
        let m = &c.metrics;
        println!(
            "{:>3}  {:<28} {:>10} {:>10.2} {:>10.2} {:>10.2} {:>8} {:>8.2} {:>8}",
            i + 1,
            ab_optimize::format_params(&c.params),
            c.score.map(|x| format!("{x:.4}")).unwrap_or_else(|| "—".into()),
            m.total_return * 100.0,
            m.cagr * 100.0,
            m.max_drawdown * 100.0,
            m.trades,
            m.win_rate * 100.0,
            m.profit_factor.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        );
    }
    if res.cells.len() > 20 {
        println!("… {} kombinasi lain (gunakan --json untuk semuanya)", res.cells.len() - 20);
    }
    Ok(())
}

fn cmd_walkforward(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let input = load_inputs(store, args)?;
    let ranges = parse_grid(args)?;
    let objective = parse_objective(args)?;
    let min_trades = flag(args, "--min-trades")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let max_combinations = flag(args, "--max-combinations")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(2000);
    let is_bars = flag(args, "--is-bars")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(750);
    let oos_bars = flag(args, "--oos-bars")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(250);
    let step_bars = flag(args, "--step-bars").and_then(|s| s.parse::<usize>().ok());
    let wf = WalkForwardConfig {
        in_sample_bars: is_bars,
        out_sample_bars: oos_bars,
        step_bars,
        anchored: has_flag(args, "--anchored"),
        objective,
        min_trades,
        max_combinations,
    };
    let res = if let Some(syms) = flag(args, "--symbols") {
        let symbols: Vec<String> = syms
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let mut series = Vec::new();
        let mut inst = input.inst.clone();
        for sym in &symbols {
            let (i, s, _meta) = store.load_series(sym)?;
            inst = i;
            series.push(s.filter_range(input.cfg.start, input.cfg.end));
        }
        let mut cfg = input.cfg.clone();
        if cfg.portfolio.is_none() {
            cfg.portfolio = Some(ab_core::PortfolioConfig {
                max_open_positions: symbols.len().max(1),
                ..Default::default()
            });
        }
        ab_optimize::walk_forward_portfolio(
            &symbols.join(","),
            &symbols,
            &series,
            &inst,
            input.benchmark.as_ref(),
            Some(input.meta.source.clone()),
            input.meta.adjusted,
            &input.strategy,
            &cfg,
            &ranges,
            &wf,
        )
        .map_err(|e| parse_err(e.to_string()))?
    } else {
        walk_forward(
            &input.meta.instrument.symbol,
            &input.inst,
            &input.series.bars,
            input.benchmark.as_ref(),
            Some(input.meta.source.clone()),
            input.meta.adjusted,
            &input.strategy,
            &input.cfg,
            &ranges,
            &wf,
        )
        .map_err(|e| parse_err(e.to_string()))?
    };

    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
        return Ok(());
    }
    println!(
        "Walk-Forward {} — {} · {} window · {} ms",
        input.meta.instrument.symbol,
        res.strategy,
        res.windows.len(),
        res.elapsed_ms
    );
    println!(
        "{:>2}  {:<10} {:<10} {:<10} {:<10}  {:<24} {:>9} {:>9} {:>8}",
        "#", "IS MULAI", "IS AKHIR", "OOS MULAI", "OOS AKHIR", "PARAM TERBAIK", "IS RET%", "OOS RET%", "TRADE"
    );
    for w in &res.windows {
        println!(
            "{:>2}  {:<10} {:<10} {:<10} {:<10}  {:<24} {:>9.2} {:>9.2} {:>8}",
            w.index + 1,
            time::format_date(w.is_start_ts),
            time::format_date(w.is_end_ts),
            time::format_date(w.oos_start_ts),
            time::format_date(w.oos_end_ts),
            ab_optimize::format_params(&w.best_params),
            w.is_metrics.total_return * 100.0,
            w.oos_metrics.total_return * 100.0,
            w.oos_metrics.trades,
        );
    }
    let m = &res.combined_metrics;
    println!();
    println!("Kurva OOS gabungan ({} trade):", m.trades);
    println!(
        "Total return : {:.2}%   CAGR: {:.2}%   Max DD: {:.2}%",
        m.total_return * 100.0,
        m.cagr * 100.0,
        m.max_drawdown * 100.0
    );
    println!(
        "Sharpe       : {}   Win rate: {:.2}%   Profit factor: {}   Efisiensi OOS/IS: {}",
        m.sharpe.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        m.win_rate * 100.0,
        m.profit_factor.map(|x| format!("{x:.2}")).unwrap_or_else(|| "—".into()),
        res.oos_efficiency
            .map(|x| format!("{x:.2}"))
            .unwrap_or_else(|| "—".into())
    );
    Ok(())
}

fn cmd_montecarlo(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let id = flag(args, "--run").or_else(|| args.first().cloned());
    let Some(id) = id else {
        return Err(parse_err("pemakaian: amirust montecarlo --run <RUN_ID> [--runs 1000] [--seed 42]"));
    };
    let result = store.load_run(&id)?;
    let method = match flag(args, "--method").as_deref() {
        Some("trade_bootstrap") | Some("trade") => MonteCarloMethod::TradeBootstrap,
        Some("position_size") => MonteCarloMethod::PositionSize,
        Some("equity_changes") => MonteCarloMethod::EquityChanges,
        _ => MonteCarloMethod::DailyReturns,
    };
    let cfg = MonteCarloConfig {
        runs: flag(args, "--runs").and_then(|s| s.parse().ok()).unwrap_or(1000),
        seed: flag(args, "--seed").and_then(|s| s.parse().ok()).unwrap_or(42),
        method,
        horizon_days: flag(args, "--horizon").and_then(|s| s.parse().ok()),
        pos_size_shares: flag(args, "--pos-shares").and_then(|s| s.parse().ok()),
        pos_size_value: flag(args, "--pos-value").and_then(|s| s.parse().ok()),
        pos_size_pct_equity: flag(args, "--pos-pct").and_then(|s| s.parse().ok()),
        negative_drawdown: has_flag(args, "--negative-drawdown"),
    };
    let res = monte_carlo(&result, &cfg).map_err(|e| parse_err(e.to_string()))?;
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
        return Ok(());
    }
    println!(
        "Monte Carlo {} · {} simulasi · seed {} · horizon {} · metode {:?}",
        result.manifest.symbol, res.runs, res.seed, res.horizon, res.method
    );
    println!(
        "Observasi aktual: return {:.2}% · max DD {:.2}% · {} trade",
        res.observed_total_return * 100.0,
        res.observed_max_drawdown * 100.0,
        res.observed_trades
    );
    println!(
        "{:<16} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "METRIK", "P5", "P25", "P50", "P75", "P95", "MEAN"
    );
    let row = |name: &str, p: &ab_optimize::Percentiles, pct: bool| {
        if pct {
            println!(
                "{:<16} {:>9.2}% {:>9.2}% {:>9.2}% {:>9.2}% {:>9.2}% {:>9.2}%",
                name,
                p.p5 * 100.0,
                p.p25 * 100.0,
                p.p50 * 100.0,
                p.p75 * 100.0,
                p.p95 * 100.0,
                p.mean * 100.0
            );
        } else {
            println!(
                "{:<16} {:>10.0} {:>10.0} {:>10.0} {:>10.0} {:>10.0} {:>10.0}",
                name, p.p5, p.p25, p.p50, p.p75, p.p95, p.mean
            );
        }
    };
    row("Total return", &res.total_return, true);
    row("Max drawdown", &res.max_drawdown, true);
    row("Ekuitas akhir", &res.final_equity, false);
    println!(
        "Probabilitas profit: {:.1}% · P(DD > 20%): {:.1}% · P(DD > 30%): {:.1}%",
        res.prob_profit * 100.0,
        res.prob_drawdown_gt_20 * 100.0,
        res.prob_drawdown_gt_30 * 100.0
    );
    Ok(())
}

fn cmd_scan_explore(store: &Store, args: &[String], explore: bool) -> ab_data::DataResult<()> {
    let symbols = parse_universe(args)?;
    if symbols.is_empty() {
        return Err(parse_err("scan/explore butuh --symbols A,B,C atau --universe file.csv"));
    }
    let strategy = parse_strategy(args)?;
    let start = flag(args, "--start").and_then(|s| time::parse_date_ms(&s));
    let end = flag(args, "--end").and_then(|s| time::parse_date_ms(&s));
    let all_series = if selection_needs_foreign(&strategy) {
        store.load_all_series().unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut meta_series: std::collections::HashMap<String, BarSeries> = std::collections::HashMap::new();
    for s in &all_series {
        meta_series.insert(s.symbol.to_ascii_uppercase(), s.clone());
    }
    let mut rows = Vec::<serde_json::Value>::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut sort_spec: Vec<(String, bool)> = Vec::new();
    for sym in &symbols {
        let Ok((_inst, series, _meta)) = store.load_series(sym) else { continue };
        let filtered = series.filter_range(start, end);
        if filtered.bars.is_empty() { continue; }
        let mut fmap = meta_series.clone();
        fmap.insert(sym.to_ascii_uppercase(), filtered.clone());
        let mut run = RunState::default();
        run.action = if explore { 4.0 } else { 3.0 };
        let sig = generate_with_ctx(&strategy, sym, &filtered.bars, Some(&fmap), &mut run)
            .map_err(|e| parse_err(e.to_string()))?;
        for w in &run.warnings {
            if !warnings.contains(w) { warnings.push(w.clone()); }
        }
        if sig.sort_columns.len() > 0 && sort_spec.is_empty() { sort_spec = sig.sort_columns.clone(); }
        for i in 0..filtered.bars.len() {
            let pass = if explore {
                sig.filter.as_ref().map(|f| f.get(i).copied().unwrap_or(false)).unwrap_or(false)
            } else if sig.filter.is_some() {
                sig.filter.as_ref().map(|f| f.get(i).copied().unwrap_or(false)).unwrap_or(false)
            } else {
                sig.entry_long.get(i).copied().unwrap_or(false)
                    || sig.exit_long.get(i).copied().unwrap_or(false)
                    || sig.entry_short.get(i).copied().unwrap_or(false)
                    || sig.exit_short.get(i).copied().unwrap_or(false)
            };
            if !pass { continue; }
            let b = &filtered.bars[i];
            if explore {
                let mut cols = serde_json::Map::new();
                for c in &sig.columns {
                    cols.insert(c.name.clone(), json!(c.values.get(i).copied().unwrap_or(f64::NAN)));
                }
                let mut tcols = serde_json::Map::new();
                for c in &sig.text_columns {
                    tcols.insert(c.name.clone(), json!(c.values.get(i).cloned().unwrap_or_default()));
                }
                rows.push(json!({
                    "symbol": sym, "ts": b.ts, "date": time::format_date(b.ts),
                    "bar": i, "close": b.close, "columns": cols, "text_columns": tcols
                }));
            } else {
                rows.push(json!({
                    "symbol": sym, "ts": b.ts, "date": time::format_date(b.ts), "bar": i,
                    "close": b.close,
                    "buy": sig.entry_long.get(i).copied().unwrap_or(false),
                    "sell": sig.exit_long.get(i).copied().unwrap_or(false),
                    "short": sig.entry_short.get(i).copied().unwrap_or(false),
                    "cover": sig.exit_short.get(i).copied().unwrap_or(false),
                    "filter": sig.filter.as_ref().and_then(|f| f.get(i).copied()).unwrap_or(false),
                }));
            }
        }
    }
    if explore && !sort_spec.is_empty() {
        let key_of = |row: &serde_json::Value, name: &str| -> f64 {
            if let Some(v) = row.get("columns").and_then(|c| c.get(name)).and_then(|v| v.as_f64()) { return v; }
            if let Some(v) = row.get("text_columns").and_then(|c| c.get(name)).and_then(|v| v.as_str()) {
                return v.parse::<f64>().unwrap_or(f64::NAN);
            }
            row.get(name).and_then(|v| v.as_f64()).unwrap_or(f64::NAN)
        };
        rows.sort_by(|a, b| {
            for (name, asc) in &sort_spec {
                let va = key_of(a, name);
                let vb = key_of(b, name);
                let ord = match (va.is_finite(), vb.is_finite()) {
                    (true, true) => va.partial_cmp(&vb).unwrap_or(std::cmp::Ordering::Equal),
                    (true, false) => std::cmp::Ordering::Less,
                    (false, true) => std::cmp::Ordering::Greater,
                    _ => std::cmp::Ordering::Equal,
                };
                let ord = if *asc { ord } else { ord.reverse() };
                if ord != std::cmp::Ordering::Equal { return ord; }
            }
            std::cmp::Ordering::Equal
        });
    }
    for w in &warnings {
        eprintln!("peringatan: {w}");
    }
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&json!({
            "rows": rows, "warnings": warnings
        })).unwrap_or_default());
        return Ok(());
    }
    for row in &rows {
        if explore {
            let cols = row.get("columns").and_then(|c| c.as_object()).cloned().unwrap_or_default();
            let extra = cols.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
            let tcols = row.get("text_columns").and_then(|c| c.as_object()).cloned().unwrap_or_default();
            let text = tcols.iter().map(|(k, v)| format!("{k}={}", v.as_str().unwrap_or(""))).collect::<Vec<_>>().join(" ");
            println!("{} {} {}", row["symbol"].as_str().unwrap_or(""), row["date"].as_str().unwrap_or(""), format!("{extra} {text}").trim());
        } else {
            println!("{} {} buy={} sell={} filter={}", row["symbol"].as_str().unwrap_or(""), row["date"].as_str().unwrap_or(""), row["buy"], row["sell"], row["filter"]);
        }
    }
    println!("{} baris", rows.len());
    Ok(())
}

fn cmd_export(store: &Store, args: &[String]) -> ab_data::DataResult<()> {
    let Some(id) = args.first().filter(|a| !a.starts_with("--")) else {
        return Err(parse_err("pemakaian: amirust export <RUN_ID> [--format html|csv|equity_csv|json] [--out <FILE>]"));
    };
    let result = store.load_run(id)?;
    let fmt = flag(args, "--format").unwrap_or_else(|| "html".into());
    if fmt.eq_ignore_ascii_case("html_bundle") {
        let dir = flag(args, "--out").unwrap_or_else(|| "amirust-bundle".into());
        fs::create_dir_all(&dir)?;
        let files = ab_report::report_html_bundle(&result);
        for (name, body) in &files {
            fs::write(std::path::Path::new(&dir).join(name), body)?;
        }
        println!("Tersimpan: {dir}/ ({} file, format html_bundle)", files.len());
        return Ok(());
    }
    let (body, ext): (Vec<u8>, &str) = match fmt.to_ascii_lowercase().as_str() {
        "html" | "htm" => (report_html(&result).into_bytes(), "html"),
        "pdf" => (report_pdf(&result), "pdf"),
        "csv" | "trades" | "trades_csv" => (trades_csv(&result).into_bytes(), "csv"),
        "equity_csv" | "equity" => (equity_csv(&result).into_bytes(), "csv"),
        "orders_csv" | "orders" => (orders_csv(&result).into_bytes(), "csv"),
        "json" => (report_json(&result).into_bytes(), "json"),
        other => return Err(parse_err(format!("format ekspor tidak dikenal: {other}"))),
    };
    match flag(args, "--out") {
        Some(path) => {
            let bytes = body.len();
            fs::write(&path, body)?;
            println!("Tersimpan: {path} ({bytes} byte, format {ext})");
        }
        None => {
            use std::io::Write;
            let _ = std::io::stdout().write_all(&body);
        }
    }
    Ok(())
}
