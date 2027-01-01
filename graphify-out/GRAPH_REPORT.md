# Graph Report - amirust  (2027-01-01)

## Corpus Check
- 965 files · ~106,492 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 910 file(s) not represented in the graph (top: .csv 909, (none) 1)
- WARNING: 910 of 1876 files seen (49%) have no supported extractor and are missing from this graph entirely. It may look complete while representing only part of the codebase.

## Summary
- 1173 nodes · 2949 edges · 53 communities (46 shown, 7 thin omitted)
- Extraction: 95% EXTRACTED · 5% INFERRED · 0% AMBIGUOUS · INFERRED: 154 edges (avg confidence: 0.77)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `7959dcaf`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- Side
- ab-server/src/main.rs
- mod.rs
- App.svelte
- ab-indicators/src/lib.rs
- ab-cli/src/main.rs
- Parser
- types.ts
- ab-report/src/lib.rs
- ab-engine/src/lib.rs
- RobustnessPanel.svelte
- Rng
- ResultsPanel.svelte
- Objective
- Value
- Value
- grid_search
- package.json
- 1. Fitur yang sudah berjalan
- CandleChart.svelte
- ab-core/src/lib.rs
- PortSim
- BacktestMode
- PendingKind
- compilerOptions
- base_cfg
- ab-strategy/src/lib.rs
- .default
- SlippageModel
- src/portfolio.rs
- CommissionModel
- ab-core
- ab-optimize/src/lib.rs
- SizingModel
- StrategySelection
- StrategyPlan
- EngineError
- run.sh
- AGENTS.md
- hex
- Instrument
- Stmt
- TokKind
- StrategyError
- BacktestResult
- BacktestModule.svelte
- api.ts
- ChartModule.svelte
- WatchlistModule.svelte
- EquityChart.svelte
- scripts
- svelte
- config

## God Nodes (most connected - your core abstractions)
1. `StrategyError` - 72 edges
2. `Store` - 36 edges
3. `Parser` - 36 edges
4. `run_backtest()` - 35 edges
5. `run_backtest_portfolio()` - 34 edges
6. `BarSeries` - 33 edges
7. `Value` - 29 edges
8. `StrategySelection` - 29 edges
9. `grid_search()` - 29 edges
10. `BacktestConfig` - 28 edges

## Surprising Connections (you probably didn't know these)
- `API Server` --references--> `BacktestResult`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `Backtest engine (`crates/ab-engine`)` --references--> `PortfolioConfig`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `5. Keterbatasan & Roadmap` --references--> `PortfolioConfig`  [INFERRED]
  README.md → apps/web/src/lib/types.ts
- `run_backtest_portfolio()` --calls--> `finite()`  [INFERRED]
  crates/ab-engine/src/portfolio.rs → crates/ab-engine/src/lib.rs
- `run_backtest_portfolio()` --calls--> `evaluate_stops()`  [INFERRED]
  crates/ab-engine/src/portfolio.rs → crates/ab-engine/src/lib.rs

## Import Cycles
- 2-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs`
- 2-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 2-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/store.rs -> crates/ab-data/src/lib.rs`
- 2-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/yahoo.rs -> crates/ab-data/src/lib.rs`
- 2-file cycle: `crates/ab-data/src/csv_import.rs -> crates/ab-data/src/lib.rs -> crates/ab-data/src/csv_import.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 3-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`
- 3-file cycle: `crates/ab-data/src/lib.rs -> crates/ab-data/src/yahoo.rs -> crates/ab-data/src/store.rs -> crates/ab-data/src/lib.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/builtins.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/builtins.rs`
- 4-file cycle: `crates/ab-strategy/src/formula/eval.rs -> crates/ab-strategy/src/formula/parser.rs -> crates/ab-strategy/src/lib.rs -> crates/ab-strategy/src/formula/mod.rs -> crates/ab-strategy/src/formula/eval.rs`

## Communities (53 total, 7 thin omitted)

### Community 0 - "Side"
Cohesion: 0.13
Nodes (22): Side, Buy, Sell, activation_floor_reached(), check_exit(), code_to_kind(), evaluate_stops(), kind_reason_code() (+14 more)

### Community 1 - "ab-server/src/main.rs"
Cohesion: 0.06
Nodes (38): ApiError, AppState, backtest(), backtest_portfolio(), bar(), bars(), delete_symbol(), fetch_symbol() (+30 more)

### Community 2 - "mod.rs"
Cohesion: 0.13
Nodes (29): ExprKind, Binary, Call, Index, Num, Str, Ternary, Unary (+21 more)

### Community 3 - "App.svelte"
Cohesion: 0.07
Nodes (53): activeModule, addUniverseInput(), applyOptimizedParams(), applyTemplateByName(), bars, buildBasePayload(), buildConfigPayload(), buildPortfolioConfig() (+45 more)

### Community 4 - "ab-indicators/src/lib.rs"
Cohesion: 0.08
Nodes (48): adx(), adx_and_mfi(), approx(), atr(), atr_constant_range(), bars_since(), bollinger(), cci() (+40 more)

### Community 5 - "ab-cli/src/main.rs"
Cohesion: 0.07
Nodes (44): cmd_backtest(), cmd_backtest_universe(), cmd_export(), cmd_fetch(), cmd_import(), cmd_list(), cmd_montecarlo(), cmd_optimize() (+36 more)

### Community 6 - "Parser"
Cohesion: 0.26
Nodes (3): Expr, Parser, StrategyError

### Community 7 - "types.ts"
Cohesion: 0.09
Nodes (21): curve, BacktestResult, BarPayload, EquityPoint, FormulaParam, FormulaTemplate, GridResult, HistBin (+13 more)

### Community 8 - "ab-report/src/lib.rs"
Cohesion: 0.16
Nodes (29): csv_escape(), csv_exports_have_headers_and_rows(), equity_csv(), esc(), fmt_idr(), fmt_num(), fmt_opt_num(), fmt_opt_pct() (+21 more)

### Community 9 - "ab-engine/src/lib.rs"
Cohesion: 0.16
Nodes (33): activation_floor_applies_to_fixed_stop(), APP_VERSION, apply_stop_loss_gap_through_fills_at_open(), apply_stop_loss_percent_fills_at_stop_price(), apply_stop_nbar_exits_at_close_after_n_bars(), apply_stop_profit_and_trailing(), bars_from_closes(), buy_hold_accounting() (+25 more)

### Community 10 - "RobustnessPanel.svelte"
Cohesion: 0.10
Nodes (24): activeRanges(), applyCell(), basePayload, errText(), fmtParams(), fmtVal(), formulaParamSpecs, gridParams (+16 more)

### Community 12 - "ResultsPanel.svelte"
Cohesion: 0.08
Nodes (30): basePayload, buildKpis(), heatmap, MONTHS, result, selectedTradeId, strategyDesc, strategyMode (+22 more)

### Community 13 - "Objective"
Cohesion: 0.11
Nodes (14): GridCell, GridResult, Objective, Cagr, Calmar, Expectancy, FinalEquity, ProfitFactor (+6 more)

### Community 14 - "Value"
Cohesion: 0.18
Nodes (26): arity(), bool_f(), call_builtin(), map1(), nth_arg(), period(), scalar(), time_series() (+18 more)

### Community 15 - "Value"
Cohesion: 0.22
Nodes (11): apply_binary(), apply_unary(), builtin_var(), Flow, Break, Continue, Normal, Return (+3 more)

### Community 16 - "grid_search"
Cohesion: 0.20
Nodes (16): combo_count(), expand_combos(), grid_search(), OptimizeError, Engine, InvalidConfig, InvalidRange, NoData (+8 more)

### Community 17 - "package.json"
Cohesion: 0.19
Nodes (12): devDependencies, svelte@^5.19.0, @sveltejs/vite-plugin-svelte@^5.0.3, typescript@^5.7.3, vite@^6.0.11, name, private, type (+4 more)

### Community 18 - "1. Fitur yang sudah berjalan"
Cohesion: 0.09
Nodes (23): PortfolioBacktestPayload, PortfolioConfig, 1. Fitur yang sudah berjalan, 2. Cara Menjalankan, 3. Struktur Proyek, 4. Verifikasi yang sudah dijalankan, 5. Keterbatasan & Roadmap, AmiRust — Backtest Saham IDX (Rust + GUI Interaktif) (+15 more)

### Community 19 - "CandleChart.svelte"
Cohesion: 0.12
Nodes (13): applyFormulaLines(), applyLines(), bars, chartHeight, emptyMessage, FORMULA_COLORS, formulaLines, lineSeries (+5 more)

### Community 20 - "ab-core/src/lib.rs"
Cohesion: 0.13
Nodes (5): civil_from_days(), days_from_civil(), format_date(), parse_date_ms(), year_month()

### Community 21 - "PortSim"
Cohesion: 0.23
Nodes (3): EntryCandidate, PortSim, select_entries()

### Community 22 - "BacktestMode"
Cohesion: 0.20
Nodes (9): BacktestMode, Raw, Raw2, Raw2Multi, RawMulti, Regular, Rotational, portfolio_config_defaults() (+1 more)

### Community 23 - "PendingKind"
Cohesion: 0.21
Nodes (8): exit_reason_code(), Pending, PendingKind, CloseLong, CloseShort, OpenLong, OpenShort, Sim<'a>

### Community 24 - "compilerOptions"
Cohesion: 0.14
Nodes (13): compilerOptions, allowJs, checkJs, esModuleInterop, isolatedModules, lib, module, moduleResolution (+5 more)

### Community 25 - "base_cfg"
Cohesion: 0.30
Nodes (15): run_backtest(), base_cfg(), base_strategy(), formula(), grid_search_formula_explicit_ranges_and_errors(), grid_search_formula_uses_optimize_declarations(), grid_search_skips_invalid_combinations(), grid_search_sorts_by_objective_and_finds_best() (+7 more)

### Community 26 - "ab-strategy/src/lib.rs"
Cohesion: 0.06
Nodes (52): Bar, BarSeries, compute_metrics(), cov(), finite(), mean(), Metrics, opt() (+44 more)

### Community 27 - ".default"
Cohesion: 0.40
Nodes (4): ExecutionTiming, NextClose, NextOpen, SameClose

### Community 28 - "SlippageModel"
Cohesion: 0.29
Nodes (6): SlippageModel, Bps, None, Percent, Ticks, slippage_adjust()

### Community 29 - "src/portfolio.rs"
Cohesion: 0.12
Nodes (24): advance_ratchet(), decide(), delay_index(), ensure_book(), hint_at(), OpenPos, price_for_kind(), RatchetBook (+16 more)

### Community 30 - "CommissionModel"
Cohesion: 0.29
Nodes (6): CommissionModel, Fixed, None, Percent, PerShare, commission_for()

### Community 32 - "ab-core"
Cohesion: 0.67
Nodes (9): ab-cli, ab-core, ab-data, ab-engine, ab-indicators, ab-optimize, ab-report, ab-server (+1 more)

### Community 33 - "ab-optimize/src/lib.rs"
Cohesion: 0.11
Nodes (21): cmp_opt_desc(), default_is_bars(), default_max_combinations(), default_oos_bars(), format_params(), HistBin, histogram(), max_drawdown_of_path() (+13 more)

### Community 34 - "SizingModel"
Cohesion: 0.22
Nodes (5): default_cash(), SizingModel, FixedCapital, FixedShares, PercentEquity

### Community 35 - "StrategySelection"
Cohesion: 0.29
Nodes (6): BacktestConfig, RunManifest, StrategySelection, Builtin, Formula, BacktestReq

### Community 36 - "StrategyPlan"
Cohesion: 0.33
Nodes (4): params_json(), StrategyPlan, Builtin, Formula

### Community 37 - "EngineError"
Cohesion: 0.33
Nodes (5): EngineError, InvalidCapital, MissingPortfolioConfig, NoData, Strategy

### Community 43 - "Stmt"
Cohesion: 0.12
Nodes (16): FunctionDef, Program, Stmt, Assign, Block, Break, CompoundAssign, Continue (+8 more)

### Community 44 - "TokKind"
Cohesion: 0.10
Nodes (18): Tok, TokKind, Assign, Comma, Eof, Ident, LBrace, LBracket (+10 more)

### Community 45 - "StrategyError"
Cohesion: 0.36
Nodes (9): const_f64(), err(), collect_params(), collect_params_expr(), collect_params_stmt(), is_compound(), is_reserved_function(), parse_optimize_args() (+1 more)

### Community 46 - "BacktestResult"
Cohesion: 0.23
Nodes (10): BacktestResult, compute_monthly(), compute_yearly(), EquityPoint, finite(), MonthlyReturn, OverlaySeries, SymbolStat (+2 more)

### Community 47 - "BacktestModule.svelte"
Cohesion: 0.06
Nodes (23): activeSymbol, canRun, formulaCode, formulaError, formulaTemplates, onSetParam(), pfAllowPositionShrinking, pfBacktestMode (+15 more)

### Community 48 - "api.ts"
Cohesion: 0.14
Nodes (24): api(), BacktestPayload, deleteSymbol(), fetchSymbol(), getBars(), getFormulaParams(), getIndicators(), getRun() (+16 more)

### Community 49 - "ChartModule.svelte"
Cohesion: 0.11
Nodes (14): IndicatorConfig, IndicatorLine, Instrument, activeSymbol, bars, barsAdjusted, barsSource, chartTrades (+6 more)

### Community 50 - "WatchlistModule.svelte"
Cohesion: 0.14
Nodes (11): SymbolInfo, activeSymbol, fetching, onClearVisible(), onFetch(), onMasterChange(), onSelectAllVisible(), runMode (+3 more)

### Community 52 - "EquityChart.svelte"
Cohesion: 0.25
Nodes (4): dependencies, lightweight-charts@^4.2.3, curve, lightweight-charts

### Community 54 - "scripts"
Cohesion: 0.50
Nodes (4): scripts, build, dev, preview

## Knowledge Gaps
- **101 isolated node(s):** `NoData`, `Strategy`, `InvalidCapital`, `MissingPortfolioConfig`, `OpenLong` (+96 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 340 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **7 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `StrategyError` connect `Parser` to `ab-server/src/main.rs`, `mod.rs`, `Value`, `Value`, `ab-strategy/src/lib.rs`, `Stmt`, `TokKind`, `StrategyError`?**
  _High betweenness centrality (0.101) - this node is a cross-community bridge._
- **Are the 7 inferred relationships involving `run_backtest()` (e.g. with `cmd_backtest()` and `grid_search()`) actually correct?**
  _`run_backtest()` has 7 INFERRED edges - model-reasoned connections that need verification._
- **What connects `NoData`, `Strategy`, `InvalidCapital` to the rest of the system?**
  _101 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `Side` be split into smaller, more focused modules?**
  _Cohesion score 0.13043478260869565 - nodes in this community are weakly interconnected._
- **Why does `StrategySelection` connect `StrategySelection` to `ab-server/src/main.rs`, `ab-cli/src/main.rs`, `ab-engine/src/lib.rs`, `grid_search`, `ab-core/src/lib.rs`, `base_cfg`, `ab-strategy/src/lib.rs`, `src/portfolio.rs`, `ab-optimize/src/lib.rs`?**
  _High betweenness centrality (0.050) - this node is a cross-community bridge._
- **Are the 11 inferred relationships involving `run_backtest_portfolio()` (e.g. with `cmd_backtest_universe()` and `advance_ratchet()`) actually correct?**
  _`run_backtest_portfolio()` has 11 INFERRED edges - model-reasoned connections that need verification._
- **Should `ab-server/src/main.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.055642633228840124 - nodes in this community are weakly interconnected._