# Graph Report - amirust  (2027-01-01)

## Corpus Check
- 986 files · ~146,031 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 912 file(s) not represented in the graph (top: .csv 909, (none) 1, .icns 1)
- WARNING: 912 of 1903 files seen (48%) have no supported extractor and are missing from this graph entirely. It may look complete while representing only part of the codebase.

## Summary
- 1715 nodes · 4427 edges · 64 communities (55 shown, 9 thin omitted)
- Extraction: 95% EXTRACTED · 5% INFERRED · 0% AMBIGUOUS · INFERRED: 241 edges (avg confidence: 0.77)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `02ecc6ad`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Side
- desktop.rs
- Expr
- App.svelte
- ab-indicators/src/lib.rs
- ab-cli/src/main.rs
- Parser
- types.ts
- ab-report/src/lib.rs
- ab-engine/src/lib.rs
- RobustnessPanel.svelte
- run_backtest_with_series
- ResultsPanel.svelte
- Objective
- Value
- Value
- grid_search
- package.json
- 1. Fitur yang sudah berjalan
- CandleChart.svelte
- ab-core/src/lib.rs
- BarSeries
- BacktestMode
- tests/portfolio.rs
- compilerOptions
- base_cfg
- ab-strategy/src/lib.rs
- BacktestConfig
- report_pdf
- src/portfolio.rs
- CommissionModel
- ab-server/src/lib.rs
- ab-core
- monte_carlo
- BacktesterHost
- .default
- StrategyPlan
- EngineError
- run.sh
- AGENTS.md
- bundle
- PortfolioCustomHost
- steps
- Stmt
- TokKind
- SingleCustomHost
- OrderState
- BacktestModule.svelte
- api.ts
- execution.rs
- WatchlistModule.svelte
- engines.rs
- plugin.rs
- TimeInForce
- StrategySelection
- run_custom_single
- config
- .finalize
- plugin.c
- MetricAcc
- BacktestResult
- default.json

## God Nodes (most connected - your core abstractions)
1. `StrategyError` - 87 edges
2. `BarSeries` - 57 edges
3. `StrategySelection` - 51 edges
4. `run_f()` - 47 edges
5. `Value` - 46 edges
6. `SingleCustomHost` - 45 edges
7. `Store` - 42 edges
8. `PortfolioCustomHost` - 38 edges
9. `run_backtest_portfolio_masked()` - 38 edges
10. `SignalSet` - 37 edges

## Surprising Connections (you probably didn't know these)
- `API Server` --references--> `BacktestResult`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `Laporan (`crates/ab-report`)` --references--> `BacktestResult`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `Backtest engine (`crates/ab-engine`)` --references--> `PortfolioConfig`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `5. Keterbatasan & Roadmap` --references--> `PortfolioConfig`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `Optimasi & uji robustness (`crates/ab-optimize`)` --references--> `GridResult`  [INFERRED]
  README.md → apps/web/src/lib/types.ts

## Import Cycles
- 2-file cycle: `crates/ab-data/src/csv_import.rs -> crates/ab-data/src/lib.rs -> crates/ab-data/src/csv_import.rs`
- 2-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/store.rs -> crates/ab-data/src/lib.rs`
- 2-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/yahoo.rs -> crates/ab-data/src/lib.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs`
- 2-file cycle: `crates/ab-report/src/lib.rs -> crates/ab-report/src/pdf.rs -> crates/ab-report/src/lib.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 3-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/yahoo.rs -> crates/ab-data/src/store.rs -> crates/ab-data/src/lib.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/eval.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`

## Communities (64 total, 9 thin omitted)

### Community 0 - "Side"
Cohesion: 0.08
Nodes (33): Side, Buy, Sell, SlippageModel, Bps, None, Percent, Ticks (+25 more)

### Community 1 - "desktop.rs"
Cohesion: 0.12
Nodes (11): resolve_web_dir(), run(), start_desktop(), acquire_instance_lock(), bind_loopback_ephemeral(), data_dir_prefers_env_and_migrates_local_data(), instance_lock_blocks_second_instance_and_cleans_up(), InstanceLock (+3 more)

### Community 2 - "Expr"
Cohesion: 0.12
Nodes (20): Expr, ExprKind, Binary, Call, Index, Member, MethodCall, Num (+12 more)

### Community 3 - "App.svelte"
Cohesion: 0.06
Nodes (55): activeModule, addUniverseInput(), applyOptimizedParams(), applyTemplateByName(), bars, buildBasePayload(), buildConfigPayload(), buildPortfolioConfig() (+47 more)

### Community 4 - "ab-indicators/src/lib.rs"
Cohesion: 0.08
Nodes (48): adx(), adx_and_mfi(), approx(), atr(), atr_constant_range(), bars_since(), bollinger(), cci() (+40 more)

### Community 5 - "ab-cli/src/main.rs"
Cohesion: 0.06
Nodes (46): cmd_backtest(), cmd_backtest_universe(), cmd_export(), cmd_fetch(), cmd_import(), cmd_list(), cmd_montecarlo(), cmd_optimize() (+38 more)

### Community 7 - "types.ts"
Cohesion: 0.08
Nodes (19): curve, curve, BarPayload, EquityPoint, FormulaTemplate, HistBin, Manifest, Metrics (+11 more)

### Community 8 - "ab-report/src/lib.rs"
Cohesion: 0.15
Nodes (40): bundle_page(), bundle_stats_table(), csv_escape(), csv_exports_have_headers_and_rows(), equity_csv(), esc(), fmt_idr(), fmt_num() (+32 more)

### Community 9 - "ab-engine/src/lib.rs"
Cohesion: 0.11
Nodes (56): account_margin_100_does_not_change_regular_stock(), activation_floor_applies_to_fixed_stop(), allow_same_bar_exit_false_blocks_stop_on_entry_bar(), APP_VERSION, apply_stop_loss_gap_through_fills_at_open(), apply_stop_loss_percent_fills_at_stop_price(), apply_stop_nbar_exits_at_close_after_n_bars(), apply_stop_profit_and_trailing() (+48 more)

### Community 10 - "RobustnessPanel.svelte"
Cohesion: 0.09
Nodes (25): activeRanges(), applyCell(), basePayload, errText(), fmtParams(), fmtVal(), formulaParamSpecs, gridParams (+17 more)

### Community 11 - "run_backtest_with_series"
Cohesion: 0.13
Nodes (21): advance_ratchet(), decide(), delay_index(), exit_reason_code(), finish_order(), hint_at(), hold_blocks_exit(), make_pending() (+13 more)

### Community 12 - "ResultsPanel.svelte"
Cohesion: 0.08
Nodes (30): basePayload, buildKpis(), heatmap, MONTHS, result, selectedTradeId, strategyDesc, strategyMode (+22 more)

### Community 13 - "Objective"
Cohesion: 0.10
Nodes (14): GridCell, Objective, Cagr, Calmar, Custom, Expectancy, FinalEquity, ProfitFactor (+6 more)

### Community 14 - "Value"
Cohesion: 0.11
Nodes (39): arity(), bool_f(), call_builtin(), map1(), nth_arg(), period(), scalar(), time_series() (+31 more)

### Community 15 - "Value"
Cohesion: 0.12
Nodes (24): apply_binary(), apply_unary(), bool_f(), builtin_var(), Flow, Break, Continue, Normal (+16 more)

### Community 16 - "grid_search"
Cohesion: 0.20
Nodes (21): cmp_opt_desc(), combo_count(), expand_all_combos(), expand_combos(), grid_search_opts_series(), OptimizeError, Engine, InvalidConfig (+13 more)

### Community 17 - "package.json"
Cohesion: 0.10
Nodes (21): dependencies, lightweight-charts@^4.2.3, devDependencies, svelte@^5.19.0, @sveltejs/vite-plugin-svelte@^5.0.3, typescript@^5.7.3, vite@^6.0.11, name (+13 more)

### Community 18 - "1. Fitur yang sudah berjalan"
Cohesion: 0.08
Nodes (27): PortfolioBacktestPayload, BacktestResult, GridResult, PortfolioConfig, PortfolioResult, 1. Fitur yang sudah berjalan, 2. Cara Menjalankan, 3. Struktur Proyek (+19 more)

### Community 19 - "CandleChart.svelte"
Cohesion: 0.06
Nodes (27): applyFormulaLines(), applyLines(), bars, chartHeight, emptyMessage, FORMULA_COLORS, formulaLines, lineSeries (+19 more)

### Community 20 - "ab-core/src/lib.rs"
Cohesion: 0.08
Nodes (9): civil_from_days(), days_from_civil(), FillRecord, format_date(), hex(), OrderRecord, parse_date_ms(), sha256_hex() (+1 more)

### Community 21 - "BarSeries"
Cohesion: 0.23
Nodes (22): cfg(), compute_metrics(), compute_split_metrics(), consecutive_wins_losses_and_largest_trade_bars(), cov(), curve_from(), finite(), k_ratio_and_standard_error_known_curve() (+14 more)

### Community 22 - "BacktestMode"
Cohesion: 0.20
Nodes (9): BacktestMode, Raw, Raw2, Raw2Multi, RawMulti, Regular, Rotational, portfolio_config_defaults() (+1 more)

### Community 23 - "tests/portfolio.rs"
Cohesion: 0.08
Nodes (30): assert_same(), cfg(), custom_backtester_portfolio_equivalent_to_default_and_skip_bar(), custom_backtester_single_equivalent_to_default_engine(), custom_single_low_level_entertrade_and_iteration_and_metrics(), custom_single_matches_with_foreign_context_and_warnings(), custom_single_script_skip_bar_and_idempotent_process(), formula() (+22 more)

### Community 24 - "compilerOptions"
Cohesion: 0.14
Nodes (13): compilerOptions, allowJs, checkJs, esModuleInterop, isolatedModules, lib, module, moduleResolution (+5 more)

### Community 25 - "base_cfg"
Cohesion: 0.18
Nodes (27): base_cfg(), base_strategy(), custom_metric_objective_and_csv_column(), format_params(), formula(), formula_optimizer_engines_run_and_are_deterministic(), formula_optimizer_unknown_option_and_engine_errors(), grid_search() (+19 more)

### Community 26 - "ab-strategy/src/lib.rs"
Cohesion: 0.05
Nodes (72): Bar, BarSeries, Composite, RunState, err(), eval_formula(), eval_formula_ctx(), eval_formula_custom() (+64 more)

### Community 27 - "BacktestConfig"
Cohesion: 0.11
Nodes (13): BacktestConfig, default_cash(), ExecutionTiming, NextClose, NextOpen, SameClose, idx_tick_size(), Instrument (+5 more)

### Community 28 - "report_pdf"
Cohesion: 0.13
Nodes (11): ascii_fold(), ascii_fold_replaces_symbols(), Builder, CONTENT_W, count_pages(), MARGIN, PAGE_H, PAGE_W (+3 more)

### Community 29 - "src/portfolio.rs"
Cohesion: 0.11
Nodes (25): OrderExecutionConfig, OpenPos, price_for_kind(), SymbolStat, compute_symbol_stats(), current_equity(), EntryCandidate, exec_due_close() (+17 more)

### Community 30 - "CommissionModel"
Cohesion: 0.22
Nodes (7): CommissionModel, Fixed, None, Percent, PerShare, Tiered, CommissionTier

### Community 31 - "ab-server/src/lib.rs"
Cohesion: 0.05
Nodes (47): ApiError, AppState, backtest(), backtest_portfolio(), bar(), bars(), build_router(), delete_symbol() (+39 more)

### Community 32 - "ab-core"
Cohesion: 0.60
Nodes (10): ab-cli, ab-core, ab-data, ab-engine, ab-indicators, ab-optimize, ab-report, ab-server (+2 more)

### Community 33 - "monte_carlo"
Cohesion: 0.11
Nodes (18): HistBin, histogram(), max_drawdown_of_path(), mc_default_runs(), mc_default_seed(), monte_carlo(), MonteCarloConfig, MonteCarloMethod (+10 more)

### Community 34 - "BacktesterHost"
Cohesion: 0.07
Nodes (4): BacktesterHost, OpenPosView, StatsView, TradeView

### Community 35 - ".default"
Cohesion: 0.50
Nodes (3): default_is_bars(), default_max_combinations(), default_oos_bars()

### Community 36 - "StrategyPlan"
Cohesion: 0.33
Nodes (4): params_json(), StrategyPlan, Builtin, Formula

### Community 37 - "EngineError"
Cohesion: 0.33
Nodes (5): EngineError, InvalidCapital, MissingPortfolioConfig, NoData, Strategy

### Community 40 - "bundle"
Cohesion: 0.07
Nodes (27): app, security, windows, build, beforeBuildCommand, beforeDevCommand, devUrl, frontendDist (+19 more)

### Community 42 - "steps"
Cohesion: 0.09
Nodes (22): runs-on, steps, strategy, jobs, build, os, name, on (+14 more)

### Community 43 - "Stmt"
Cohesion: 0.10
Nodes (25): FunctionDef, Program, Stmt, Assign, Block, Break, CompoundAssign, Continue (+17 more)

### Community 44 - "TokKind"
Cohesion: 0.11
Nodes (18): Tok, TokKind, Assign, Comma, Eof, Ident, LBrace, LBracket (+10 more)

### Community 46 - "OrderState"
Cohesion: 0.25
Nodes (7): OrderState, Cancelled, Expired, Filled, PartiallyFilled, Pending, Rejected

### Community 47 - "BacktestModule.svelte"
Cohesion: 0.06
Nodes (23): activeSymbol, canRun, formulaCode, formulaError, formulaTemplates, onSetParam(), pfAllowPositionShrinking, pfBacktestMode (+15 more)

### Community 48 - "api.ts"
Cohesion: 0.15
Nodes (24): api(), BacktestPayload, deleteSymbol(), fetchSymbol(), getBars(), getFormulaParams(), getIndicators(), getRun() (+16 more)

### Community 49 - "execution.rs"
Cohesion: 0.18
Nodes (13): OrderType, Limit, Market, Stop, StopLimit, bar(), fill_qty(), limit_buy_fills_at_limit_or_open_on_gap() (+5 more)

### Community 50 - "WatchlistModule.svelte"
Cohesion: 0.14
Nodes (11): SymbolInfo, activeSymbol, fetching, onClearVisible(), onFetch(), onMasterChange(), onSelectAllVisible(), runMode (+3 more)

### Community 51 - "engines.rs"
Cohesion: 0.22
Nodes (17): clamp_to_bounds(), cmae(), DetRng, EvalFn, grid_count(), grid_mapping_clamps_and_snaps(), invalid_evaluations_do_not_stop_engine(), quadratic() (+9 more)

### Community 52 - "plugin.rs"
Cohesion: 0.12
Nodes (10): jsonl_process_engine_protocol_timeout_and_max_eval(), plugin_c_abi_runs_and_forwards_options(), candidate_names(), eval_trampoline(), find_plugin(), jsonl_command(), lib_ext(), PluginRequest (+2 more)

### Community 53 - "TimeInForce"
Cohesion: 0.50
Nodes (3): TimeInForce, Day, Gtc

### Community 54 - "StrategySelection"
Cohesion: 0.14
Nodes (14): StrategySelection, Builtin, Formula, ManualAction, ManualActionKind, Cancel, Enter, Exit (+6 more)

### Community 55 - "run_custom_single"
Cohesion: 0.33
Nodes (3): run_custom_portfolio(), run_custom_single(), resolve_order_config()

### Community 57 - ".finalize"
Cohesion: 0.39
Nodes (5): selfmark_fill(), compute_monthly(), compute_yearly(), EquityPoint, finite()

### Community 59 - "MetricAcc"
Cohesion: 0.38
Nodes (3): finalize_metrics(), merge_metric(), MetricAcc

### Community 60 - "BacktestResult"
Cohesion: 0.29
Nodes (5): BacktestResult, MonthlyReturn, OverlaySeries, Trade, YearlyReturn

### Community 61 - "default.json"
Cohesion: 0.33
Nodes (5): description, identifier, permissions, $schema, windows

## Knowledge Gaps
- **129 isolated node(s):** `Buy`, `Sell`, `NextOpen`, `NextClose`, `SameClose` (+124 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 506 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **9 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `BarSeries` connect `ab-strategy/src/lib.rs` to `ab-cli/src/main.rs`, `ab-engine/src/lib.rs`, `run_backtest_with_series`, `Value`, `grid_search`, `ab-core/src/lib.rs`, `BarSeries`, `tests/portfolio.rs`, `base_cfg`, `src/portfolio.rs`, `ab-server/src/lib.rs`, `PortfolioCustomHost`, `SingleCustomHost`, `StrategySelection`, `run_custom_single`?**
  _High betweenness centrality (0.091) - this node is a cross-community bridge._
- **What connects `Buy`, `Sell`, `NextOpen` to the rest of the system?**
  _129 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Side` be split into smaller, more focused modules?**
  _Cohesion score 0.08067226890756303 - nodes in this community are weakly interconnected._
- **Why does `StrategyError` connect `Parser` to `Expr`, `Value`, `Value`, `tests/portfolio.rs`, `ab-strategy/src/lib.rs`, `ab-server/src/lib.rs`, `Stmt`, `TokKind`?**
  _High betweenness centrality (0.073) - this node is a cross-community bridge._
- **Should `desktop.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.11594202898550725 - nodes in this community are weakly interconnected._
- **Why does `StrategySelection` connect `StrategySelection` to `ab-cli/src/main.rs`, `ab-engine/src/lib.rs`, `run_backtest_with_series`, `grid_search`, `ab-core/src/lib.rs`, `tests/portfolio.rs`, `base_cfg`, `ab-strategy/src/lib.rs`, `BacktestConfig`, `src/portfolio.rs`, `ab-server/src/lib.rs`, `PortfolioCustomHost`, `SingleCustomHost`, `run_custom_single`?**
  _High betweenness centrality (0.056) - this node is a cross-community bridge._
- **Should `Expr` be split into smaller, more focused modules?**
  _Cohesion score 0.1225296442687747 - nodes in this community are weakly interconnected._